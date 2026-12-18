
## Wireless DMX precision (deferred 2026-12-18; research done, waiting on the user)

Report: `~/Documents/Summit Wireless DMX/REPORT.md` (local, not in git). Wedges are Rockville RockWedge LED 54W
RGBWA+UV with a built-in 2.4 GHz receiver (7 group colours); the Donner 2.4G kit is the reverse-engineered nRF24-clone
family (250 kbps, no acks/FEC, 19×28-slot packets, ~33 Hz per universe, one fixed channel). Not Bluetooth.

Software (no hardware needed; do first when resumed):
- One clock for render + Control One send (today 44 Hz render vs 40 Hz send, beating).
- Per-universe "light lead" (send early by measured link latency), in Settings.
- Wireless link model in the 3D stage: preview a show "as the link will show it"; score generation against it.
- Precision mode for generation: minimum flash length, held blackouts, strobe rates that divide the link rate; prefer
  the wedge's own strobe channel (ch 8) for fast strobes. Keep constant refresh (never send-on-change on this link).

Needs the user (ask before any of this):
- Photo/label of the transmitter that drives the wedges; does a Donner receiver follow the same transmitter/group?
- How the pixel bars connect; which Control One output feeds what; static rig? cables to wedges acceptable (~$30 fix)?
- Transmitter/router placement; Mac on 2.4 or 5 GHz; wedge behaviour when the transmitter is off.
- OK to run a camera-measured flash calibration through the Control One (never without it).
- Optional builds: ~$15 receive-only ESP32+nRF24 monitor dongle; custom transmitter on a new dev board speaking the
  Donner-style protocol (>100 Hz for the wedges' 4 packets, chosen channel). Never reflash existing devices.
