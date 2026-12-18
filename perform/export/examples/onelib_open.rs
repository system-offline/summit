//! Decrypt an exportLibrary.db with Summit's SQLCipher (sqlcipher.rs) into a scratch dir and list its tables.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let c = summit_export::onelib::open_decrypted(std::path::Path::new(&a[1]), std::path::Path::new(&a[2])).unwrap();
    let ic: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    let names: Vec<String> = c.prepare("SELECT name FROM menuItem").unwrap().query_map([], |r| r.get(0)).unwrap().map(|x| x.unwrap()).collect();
    println!("integrity {ic}; artists {names:?}");
}
