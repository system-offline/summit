//! SoundSwitch Control One: print the exact USB bulk transfers the driver would make, without touching
//! the device. The real device is only ever opened through `pe_light_set_output(h, 3, …)`.
//!
//!   control_one --dry-run          the supervised first-test sequence, run through the real driver
//!                                  code against a printing mock transport
//!   control_one --list             read-only USB enumeration (opens nothing)
use std::sync::{Arc, Mutex};
use std::time::Duration;

use perform_lighting::output::control_one::*;
use perform_lighting::output::DmxOutput;

struct Printer(Arc<Mutex<Vec<(Vec<u8>, Duration)>>>);
struct PrintLink(Arc<Mutex<Vec<(Vec<u8>, Duration)>>>);
impl UsbLink for PrintLink {
    fn bulk_out(&mut self, data: &[u8], timeout: Duration) -> Result<(), UsbError> {
        self.0.lock().unwrap().push((data.to_vec(), timeout));
        Ok(())
    }
}
impl UsbConnector for Printer {
    fn connect(&mut self) -> Result<(Box<dyn UsbLink>, Model), UsbError> {
        Ok((Box::new(PrintLink(self.0.clone())), Model::ControlOne))
    }
}

fn hex(b: &[u8]) -> String {
    let mut s = String::new();
    // header in full; slots as runs ("512 × 00") so the output stays readable but exact
    let (head, slots) = if b.len() == FRAME_LEN { (&b[..10], Some(&b[10..])) } else { (b, None) };
    s.push_str(&head.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" "));
    if let Some(sl) = slots {
        s.push_str(" | slots:");
        let mut i = 0;
        while i < sl.len() {
            let v = sl[i];
            let mut j = i;
            while j < sl.len() && sl[j] == v {
                j += 1;
            }
            s.push_str(&format!(" [{}..{}]={:02X}", i + 1, j, v));
            i = j;
        }
    }
    s
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--list") {
        let d = discover();
        if d.is_empty() {
            println!("no Control One / Micro DMX on the bus (15E4:0054 / 0053 / 005A)");
        }
        for x in d {
            println!("{} {:04X}:{:04X} rev {:04X} serial {:?} location {:08X}", x.model.name(), x.vendor_id, x.product_id, x.device_version, x.serial, x.location_id);
        }
        return;
    }
    if !args.iter().any(|a| a == "--dry-run") {
        eprintln!("refusing: this example never talks to the device. Use --dry-run (print bytes) or --list.\n\
                   The real Control One is only opened by an explicit pe_light_set_output(h, 3, …) (supervised test).");
        std::process::exit(2);
    }
    let log = Arc::new(Mutex::new(vec![]));
    let mut out = ControlOne::with_connector(Box::new(Printer(log.clone())));
    std::thread::sleep(Duration::from_millis(5));
    // step 1: all-zero frames on both universes
    out.send(&[(0, [0; 512]), (1, [0; 512])]).ok();
    std::thread::sleep(Duration::from_millis(30));
    // step 2: one fixture at a low level: MAIN wedge 1 (universe 1 @1): dimmer 10 %, red full
    let mut u1 = [0u8; 512];
    u1[0] = 25;
    u1[1] = 255;
    out.send(&[(0, [0; 512]), (1, u1)]).ok();
    std::thread::sleep(Duration::from_millis(30));
    // step 3: lighting off → blackout, release
    out.blackout(&[0, 1]);
    drop(out);
    println!("Dry run: SoundSwitch Control One (15E4:0054), interface {INTERFACE}, bulk OUT EP 0x{EP_OUT:02X}");
    println!("open: set_configuration(1) (errors ignored), claim_interface(0); then, every {} ms:", PERIOD.as_millis());
    for (i, (b, t)) in log.lock().unwrap().iter().enumerate() {
        let what = if b[4] == 2 { "control (jack modes)".to_string() } else { format!("DMX universe {}", b[8]) };
        println!("#{i:<2} {:>3} B, timeout {} ms, {what}: {}", b.len(), t.as_millis(), hex(b));
    }
    println!("then: interface released (dropping the handle).");
}
