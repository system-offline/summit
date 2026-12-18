# Auto-scripter evaluation (Summit vs the user's SoundSwitch auto-scripts)

Read-only on SoundSwitch, rekordbox.xml (an export in ~/Documents), summit.db and the music files.
Run from a scratch directory (outputs go to the cwd):

    python3 .../prep.py 60 0 tracks.json        # sample SS-scripted tracks with a rekordbox grid → tracks.json, gt/*.json
    cargo build --release -p perform_lighting --examples
    .../target/release/examples/autoscript_batch tracks.json out club 8   # analysis + show per track
    python3 .../eval.py out [-v]                 # grid vs rekordbox, sections vs SoundSwitch look changes
    python3 .../showeval.py out                  # rendered-show comparison (needs out/*.rig.json: see LIGHTING.md)
    python3 .../bykind.py out                    # what SoundSwitch does per detected section kind

`matched.json` (SoundSwitch GUID ↔ library path) and `venue.json` (MAIN/home fixture ids) come from the
SOUNDSWITCH.md research. Numbers: LIGHTING.md › Auto-scripter.
