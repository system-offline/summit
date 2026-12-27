# Summit changelog

Newest first. Each release is a build from the release train (`~/summit/mac/build/Summit.app`).

## Release 41 · 2026-12-25 · 0f609b35

- **SYNC matches the tempo only.** A synced deck takes the master's tempo and keeps following it, and nothing moves the track any more: not pressing SYNC, starting it, a cue or hot cue, searching through it, or letting go of the jog. Wherever your hands put it, with the jog's edge or its top, it stays. The old way (the deck is also put on the master's beat and held there) is in Settings › Perform screen › Sync matches › Tempo and beat.
- **4-channel max Rekordbox Classic horizontal layout:** Perform's deck switcher is capped at `2 | 4` channels (defaulting to 4 channels on launch), decks numbered `1–4`, hot cues `A–H` in Rekordbox's default palette, saturated Rekordbox RGB waveforms, and a roomy crate below.
- **External Mixer primary view (`EXT MIXER` / `INT MIXER`):** Perform launches in External Mixer view (no software mixer, EQ knobs, channel faders, tempo sliders, or open Beat FX rack), with one click (or `⌥⌘C`) bringing back `INT MIXER` for Mac-only prep and testing.
- **Sharp 0 px corners and clean 1 px separators:** Replaced rounded control corners across Perform with flat square controls and crisp 1 px hairline dividers.
- **Booth-ready 2×2 decks:** Added top deck-color `ON AIR` accent bars, `ON AIR` / `CUED` status badges, live 10-segment per-deck signal meters, larger remaining time readouts, always-visible Quantize (`Q`), and compact `PLAY` / `CUE` / `SYNC` / `MASTER` / `Q` / `KEY` + 8 hot cue pads on one row.
- **Visual Load Lock and Spacebar Browse Expand:** Playing decks dim their `LOAD` button in the crate with a top lock bar, and pressing `Space` on Perform (or clicking `BROWSE`) expands the track list to full height (`Space` or `Esc` returns to the 4 decks).
- **The channel EQ is a true DJ EQ.** HI, MID and LOW now work like a club mixer's: a low shelf (180 Hz), a wide mid bell around 1 kHz, and a high shelf (5 kHz) that overlap gently, from −26 dB to +6 dB. Turned all the way down, all three still leave the track there, quietly. This is the default; the isolator (three full bands that cut to silence) is unchanged, in the knobs' right-click menu and Settings › Audio output. Switching between the two while a track plays makes no click.
- **Headphone monitoring & MASTER CUE.** Headphone Master is now tapped before Master Volume (turning Master down to 0 leaves full Master in headphones, phase-aligned through the look-ahead limiters), CUE/MASTER mixing uses a constant-power law in both Blend and Split Mono modes, and a `M.CUE` toggle (plus DDJ-FLX10 `MasterCue` mapping) routes Master into headphones independently.
- **Per-channel live level meters & FLX10 LED ladders.** Added pre-fader stereo level meters beside every channel fader with calibrated DJM-style green/amber/red zones, nominal dB scale ticks (0 / −6 / −12 / −18 dBFS), and 2.5 s latching click-to-clear CLIP LEDs on channel and master meters (0 SwiftUI overhead at 120 Hz), plus DDJ-FLX10/Pioneer channel and master hardware LED ladder output.
- **Selectable crossfader & channel fader curves, A/T/B assign, TRIM & Headroom.** Added Sharp (with 1–5% cut lag & 2.5 ms smoothing), Constant, and Smooth crossfader curves plus Reverse (Hamster) and Disable (Thru); added Fast, Linear, and Smooth channel fader curves and fixed channel fader double-click reset to unity (100%); added per-channel `A | T | B` crossfader assign toggles; remapped TRIM to `−∞ .. +9 dB` (clean mute at bottom); added an explicit Master Headroom pad (`0 / −3 / −6 / −9 / −12 dB`, Mac default `−6 dB`); switched Limiter OFF to a linear ±1.0 clamp; and fixed Fidelity Ledger so loud headphones never report false Master limiting/clipping.
- **Post-fader, post-stretcher Stem Beat FX & extended Filter/Beat FX.** Vocal/Drum Echo, Reverb, Spiral, and Helix tails now keep ringing naturally after pulling the channel fader or crossfader down and never pass through the keylock time-stretcher. Low-pass sweeps down to 22 Hz (clean kill in the final 4%) and high-pass up to 15 kHz while keeping the singing filter character; Color FX Filter and Deck Filter never double-filter in series. Added `CF.A`, `CF.B`, and `SAMPLER` Beat FX targets, `1/32` beat divisions, natural Echo FX-OFF spillover, `Noise` Color FX on empty Decks C/D, and external-mixer `BuildKnobs` protection.
- **Hot Cue Gate, Pioneer tempo ranges, jog feel, loops & Vinyl Speed.** Hold a set Hot Cue while paused to audition and return on release (press Play while holding to latch, configurable in Settings › Perform screen), and quantize Hot Cue triggers to 1/4 beat when Quantize is on while playing. Unified `±6%`, `±10%`, `±16%`, and `WIDE (±100%)` tempo ranges across engine, UI, FLX10, and XDJ-AZ. Added per-model Pioneer jog defaults, gentler outer-ring pitch bend (±18% max), tighter 7 ms scratch servo, and ~13 ms CDJ frame-stutter cueing when jogging paused in non-Vinyl mode. Made Quantize consistent across cue set and beat loops, added Auto-Cue on load, Loop `½×`/`2×`, fractional Beat Jump (`1/16`–`64`), Active Loop, Loop In/Out Adjust, XDJ-AZ Vinyl Speed Adjust (CC `0x1E`), transparent 0.00% keylock bypass, and output SRC clamping / 16-bit dither polish.

## Release 40 · 2026-12-25 · d2a4ccbb

- **Scrolling waveforms are off by default** (WAVES key in Perform's top bar, View › Scrolling Waveforms ⌥⌘L, Settings › Perform screen › Scrolling waveforms): the big lanes across the top are gone, the track list gets their room, and each deck's whole-track waveform is twice as tall. One click brings the lanes back as they were. While hidden nothing is drawn for them. With them hidden, Mix focus only hides the sidebar and the list stays whole.

## Release 39 · 2026-12-24 · 9b3aa837

- **Waveforms are colored by sound.** The new Blended look is one shape whose color shows what is sounding: bass red, mids green, highs blue, and mixes of them. Settings › Waveforms also offers 3-band (blue, amber and white layers) and the earlier Blue.
- **The whole-track overview shows the top half of the waveform,** rising from the bottom edge, with hot cue flags at the top.
- **Waveforms zoom out twice as far,** to 256 seconds.
- **The beat grid has three weights:** beats, bars, and a bold numbered line every 4 bars. It thins out smoothly as you zoom out.
- **Hot cues stand out:** a numbered flag in the pad's color at the top of the scrolling waveform, with a full-height line.
- **Decks that aren't playing, or have their fader down, are dimmed** while another deck plays (Settings › Waveforms).
- **Hide the controls your controller already has.** Settings › Perform screen chooses Always show, Hide when a controller is connected, or Always hide. The knobs, faders, pads and keys fold into one line of state per deck and the waveforms get the room. The CONTROLS key in Perform (⌥⌘C) shows or hides them for now without changing that setting. The master level and true peak stay on one thin line beside BEAT FX, and the folded BEAT FX line shows each effect's beat value.
- **Mix focus** (FOCUS key, ⌥⌘F) hides the sidebar on Perform and keeps five rows of the track list: two decks' waveforms take about half the screen. Show sidebar still opens it there, and other screens keep the sidebar as you left it.
- **Fixed: a build could close at launch** when the saved effect state covered fewer decks than the screen shows.
- **Less text on Perform:** the effect help sentence and the list's how-to hints are tooltips once a deck is loaded.

## Release 38 · 2026-12-24 · 290f833b

- **Fixed: Summit filled the Mac's memory.** Analyzing songs and separating stems left their working memory behind: 12 GB after an hour and a half, 24 GB overnight. It is now given back after every song, and a song needs about half as much while it is being worked on. Finding a new song's sections takes a little longer.
- **Waveforms line up ahead.** Each one is drawn at its deck's tempo, so the beats of synced decks meet along the whole width and you can see where two points will meet.
- **The filter sings.** It starts with a high resonance and some drive, as picked in the blind taste test. The FILTER label under the knob opens its settings; your own stay.
- **Echo and Ping Pong are clean:** no saturation. Dub Echo and Spiral keep theirs.
- **Reverb starts longer and brighter:** 8 beats, a little to the bright side.
- **Fixed: automatic cues a beat or two off.** Cue 1 could sit beside the first bar line when the intro has no drums, when a song is kept at half its measured tempo, or when its beats were measured again after the cues were made. Affected songs are redone once in the background; your own cues and beat grids are not touched.
- **Fixed: CUE started from a different place at each press** when SYNC was on. Holding CUE now always plays from the cue point, and pressing PLAY brings the deck in on the beat. Turning SYNC on no longer moves a waiting deck off its cue.
- **Return or ↓ in the Library's Artists filter** opens the first artist found, as it already did for songs.
- **Fewer permission popups.** Every build now carries the same signature, so macOS should remember your "Allow" for Music and the media library. It asks one last time.

## Release 37 · 2026-12-24 · b13d78d0

- **Fixed: scrolling and pinching did nothing** on Perform and other pages. The Tree page, kept ready in the background, went on taking every scroll and pinch.
- **Fixed: a crash when the pointer came to rest on something with a tooltip.** The tooltip's text could already be gone from memory.
- **Knobs turn the way you'd expect.** Drag up or right to raise, down or left to lower. You can grab the whole knob and its number, not just the dial. Letting go and quickly grabbing again carries on, where it used to throw the knob back to its default. The knob keeps the mouse until you let go: the pointer hides and stays where it was, so nothing can interrupt the drag and there is no screen edge to run into.
- **A new filter.** Steeper (24 dB per octave), with body at the cutoff instead of a thin sound. The deck's FILTER knob and the color filter are now the same filter. Click FILTER in the mixer for **Resonance**, **Width** (down to a narrow band) and **Drive** (warm distortion).
- **EQ or Isolator.** EQ leaves a little of the band when it is all the way down (−26 dB); Isolator cuts it completely. Right-click HI, MID or LOW, or use Settings › Audio output. EQ is the default.
- **New color effect: Smash.** Left dirties the bass, mids and highs separately; right squeezes them so everything is up front. The loudness stays about the same.
- **Warmer echoes.** Echo, Ping Pong, Spiral and Dub Echo repeat like tape: each repeat a little darker and rounder. Delay stays clean.
- **Cleaner reverb, wider flanger and phaser.** Reverb and Space leave the bass out of the room; flanger and phaser move between left and right and can be pushed harder.
- **All of the XDJ-AZ's effects.** New: Triplet Filter, Triplet Roll and Mobius. The sliders button beside each unit's ON opens an X-PAD, LOW / MID / HI ranges, a second knob for the effect, Quantize and Tap. Color FX have a PARAM knob. Long effects (16 to 64 beats) now really last that long.
- **Hide the left sidebar.** There is now a "Hide sidebar" button at the bottom of the sidebar, and "Show sidebar" at the top left brings it back (⌃⌘S does both).
- **Waveforms zoom out twice as far** (about two minutes across), with bar lines all the way. **Hot cues stand out:** thicker lines and bigger numbers with a dark edge.
- **Dropping a track works on the whole deck.** The upper part often did nothing, because an invisible list of another screen caught the track.
- **SYNC stays on when you load the next track,** and matches the new track's tempo.
- **Cleaner, fuller filter.** The resonance stays smooth at any cutoff, nothing changes just off the center, and Drive keeps the track's body and top end instead of making it quieter and duller.
- **New, much bigger reverb** (Reverb and Space): a dense, smooth, wide wash with no metallic ring, the bass kept out, and equally loud at every beat value. Turn Space back to the center and the tail rings out.
- **Volume, tempo, crossfader and lighting sliders** keep hold of the mouse until you let go, like the knobs. Letting go and grabbing again quickly carries on instead of resetting. Clicking beside the tempo handle no longer moves the tempo: drag it. Esc during a drag puts the old value back.
- **Hot cues with a hand on the jog wheel** no longer make an "eeeeh" as the sound races back.
- **Flanger, Phaser, Filter, Trans, Noise and Mobius rebuilt:** much deeper sweeps that peak on the beat, with your bass and volume left alone. Color Sweep now really cuts a hole on the left and narrows to a band on the right.
- **Smash and Crush are new.** Smash right makes a drop denser without touching the kick or the loudness; left goes from warm to filthy with the bass kept solid. Crush sounds like an old sampler (crunchy to the left, thin and glassy to the right) instead of dropping in level.
- **New Echo, Ping Pong, Spiral and Dub Echo:** warm tape repeats that stay clear and on the beat, sit back under the track, and come forward when you pull the fader, with much longer tails at high depth. Change the beats mid-echo and Echo, Ping Pong and Delay land on the new time cleanly, while Spiral bends like tape.
- **Roll, Helix, Vinyl Brake and Pitch rebuilt.** Rolls lock to the grid with the kick's attack whole, and halve or double instantly. Pitch keeps drums tight and single. Helix climbs an octave with every halving and freezes at full depth. Vinyl Brake slows like a real platter and drops back in clean.
- **Space and Dub Echo ring on** when you pull the channel fader or crossfade away, so you can leave a track with its echo. Short echo throws at long beat values no longer lose their first repeat.
- **Hot cues near the start of a synced track** no longer buzz: they come in clean and on the beat. Jumping out of a loop ends it (RELOOP brings it back), and a loop near the end of a track is shortened to fit, so the deck doesn't stop.
- **The filter keeps its volume as you sweep:** what is left comes up as the rest goes, so thinning a track out doesn't make it small.
- **DDJ-FLX10: jog wheels, channel faders and crossfader work.** They were missing from its imported map; so were those of the DDJ-1000, 800, RB, RR, RZ, RZX and WeGO4, and the DDJ-200's jogs.
- **TRIM knobs** follow the whole drag: an invisible layer lay over them.
- **The tempo slider** moves only when you drag it, never from a stray click.
- **Effects strip:** the X-PAD, LOW / MID / HI, a second knob, quantize and tap tempo are right on it, and your effect settings survive stopping and starting the audio. Mobius goes down to 1/16 beat. At 6 decks, a hidden knob no longer takes clicks meant for MID and HI.
- **New effects:** Pump (the sidechain breathing, with the kick left whole) and an eight-step gate with six patterns. FREEZE holds the reverb's tail as an endless pad, or an Echo, Ping Pong or Delay loop, while you change the track.
- **Filter characters:** Smooth, Classic, Warm and Acid. The filter is never clearly louder than the track it filters, and its Drive stays at the same loudness.
- **DDJ-FLX10 and DDJ-FLX4:** buttons that did nothing now work: LOAD, SLIP, tempo reset, crossfader assign and memory cues, and the FLX4's effect select, beat and channel switches.
- **Echo out onto the next track:** an echo left ringing over the next track moves onto that track's beat by itself. Echoes have wider, brighter repeats and end within about 8 beats of OFF, and moving an effect unit to another channel no longer clicks.
- **Reverb and Space take over at full** while the track steps back.
- **XDJ-AZ:** pressing VINYL with a hand on the platter no longer leaves the deck silent.
- **Flanger:** the end of its second knob goes through zero, for the real jet sound.
- **Controllers:** pulling the XDJ-AZ's cable with a hand on the platter no longer leaves the deck silent, CALL finds memory cues behind you when paused, and SLIP REVERSE at the very start of a track no longer stops the music. Lights are sent again a moment after plugging in.
- **Automatic gain:** quiet, dynamic records come in up to 4 dB louder.
- **Smash** is heard from the first quarter of the knob, and the **isolator's** low kill really takes the bass out.
- **Two views of Perform:** one shows only what your DDJ-FLX10, XDJ-AZ or DDJ-FLX4 reaches by hand, the other everything.
- **Known controllers connect by themselves** when they are plugged in. A fader nobody hears takes over at once; one that is heard waits, and the screen shows where it stands.
- **Key lock** no longer makes loud tracks peak 3 to 4 dB hotter, so the limiter stops pulling the whole mix down when it is on.
- **Key shift and key sync** keep bass notes in tune (they could be up to half a semitone off).
- **Tails on a big system:** the bass of echoes and reverb stays in the middle, the reverb steps back a little under the track, and a faint metallic repeat in every reverb tail is gone.
- **Sampler:** 16 pads in four banks for your own horns, shouts, drops and loops. Drop a file or track on a pad, or keep a deck's running loop, then play it from the screen or the SAMPLER pads of the DDJ-FLX10, XDJ-AZ and DDJ-FLX4. Loops start on the beat and follow the master tempo.
- **Limiter:** short peaks no longer pull the whole mix down for seconds; only real bass is held. A rare full-level peak after a quiet passage is fixed, and TRIM's help says when a dynamic track's gain leans on the limiter.
- **Several controllers at once:** each keeps its own mapping, lights and MIDI learn, and pulling one out never touches the music or the others. Maps reach decks E and F and the rest of the effect and filter controls, and there is a map for the Akai MIDImix (not yet tried on a real one).
- **Plug a controller in after starting Summit** and the sound is no longer converted twice, once Summit has seen that controller before. With empty decks Summit changes to a new output's rate by itself, and the sound output settings say when the sound is being converted.
- **Smash** no longer clicks when the knob is flicked.
- **Fixed:** sampler pads take dropped sounds every time and survive a damaged file; ejecting a playing deck on the XDJ-AZ goes silent; held pads and buttons always let go; a crash with effects on a stem at key -12 and high speed is gone.
- **The A to F load buttons** in Perform's track list work with the mouse again. Pinching or scrolling zooms the waveforms over the zoom buttons and deck letters too, and the mouse pointer always comes back after a knob drag, whatever interrupts it.
- **Build:** one knob per deck raises the tension (Lift, Echo, Roll, Pump) and DROP brings the track back on the beat, with the mouse or on the DDJ-FLX10, DDJ-FLX4 and XDJ-AZ. New effect: Endless Phaser. The flanger now goes all the way to JET.
- **Pads that teach the controller:** in your controller's view the pads on screen follow its pad mode and say what each one does, and the sampler appears with the SAMPLER pads. ENIGMA JET keeps rising or falling like the real one.
- **Many clicks are gone:** when you eject, change a roll, move an effect to another deck, or switch key lock under a stem effect. An echo on a stem rings on over the next track, stem effects keep the beat under a key shift, and six key-shifted decks use about 8 % less processor.
- **Search in Perform:** Return goes to the first track found, Return again loads it, and clicking a row takes the keyboard out of the search. A second click on a popover's button closes it.
- **Sync you can trust:** a synced deck you can hear no longer jumps when the master is scratched, stopped, ended or changed. It keeps its place and eases back onto the beat. Clicks are gone from Pitch an octave up, Build, loops closed in reverse, and effects left ringing on stems.
- **Hot cues can't be deleted by a stray click** any more: Shift-click or right-click clears one. A sampler sound still playing after you close the sampler can be stopped from the header, an effect left on a hidden deck stays visible, the bottom bar names the decks that are playing, and in the Library a click on a song takes the keyboard out of the search.
- **Smoother:** going from four to six decks and opening a deck's sound details no longer skip a frame, and Lighting's Videos page opens more smoothly.
- **Smoother start:** what Summit prepares in the background after launch now runs in much smaller pieces.
- **Eject always takes the click.** On narrower screens a hidden lights label lay over it.
- **Beat jump moves the loop.** With a loop on, a beat jump shifts the whole loop.

## Release 36 · 2026-12-23 · 5dba95ad

**Six decks**
- **Perform shows 2, 4 or 6 decks:** the new 2 | 4 | 6 switch in the header. Six decks stand in three rows, each with its hot cues, loops, beat jump, tempo, EQ and filter.
- **Decks E and F** have their own colors (pink and lime), waveforms, LOAD buttons, stems and FX buttons, and a place on the Lighting page.
- **A deck that is playing is never hidden:** Summit refuses to show fewer decks while one that would go away plays.
- **With six decks** the times stand beside PLAY, the three mixers share the crossfader, output knobs and phones mode, and BEAT FX shows one unit at a time. The section countdown and the exact tempo percentage are hidden.
- **Smooth waveforms with six decks playing:** the decks take turns updating their times and overview playheads. All at once, they made the waveforms stutter.
- **Known:** controllers reach decks A to D only.

**Screens**
- **Lighting's View, energy and panel tabs, and Songs' sort** answer in the frame of the click; the page changes in the next one.
- **Lighting's Rig, Pixel bars and Videos pages** are made while the app rests, so the first click on them only shows them.
- **Fixed:** a hidden Rig page saved up its updates for the next click anywhere on Lighting, which could then take 35 ms.
- **Fixed:** after a change of deck count, clicks on the new LOAD letters could miss until the list was scrolled.

## Release 35 · 2026-12-23 · 19fc4c8a

**Sound**
- **Loaded tracks stay in memory.** macOS could move the audio of a track that had sat unused out of memory, and the next play or cue jump then waited for it: up to 9.9 ms in the test, long enough for a dropout. Summit now holds loaded tracks (at most a quarter of the Mac's memory) until ten minutes after you last play or load something.
- **Quicker under your hands:** the default audio buffer is 128 frames instead of 256, about 5 ms less from control to sound. Settings › Audio output has a new Buffer menu (64 to 512). If sound keeps dropping out, Summit moves to the next size and tells you.
- **PLAY and set hot cues** on the screen act when you press, not when you let go.
- **No clicks:** loops under key lock, and switching on Pitch, Helix, Roll or Flanger, no longer click.
- **Key lock on or off while playing** no longer leaves a short hole in the sound.
- **Instant double under key lock** is an exact copy of the deck it comes from. The two used to sum up to 3.8 dB too quiet.
- **Clearer top end:** 44.1 kHz tracks stay flat to 18 kHz when you change the tempo without key lock.
- **Sound cards that refuse Summit's sample rate** get a much cleaner conversion, and 16-bit devices and recordings are dithered.
- **Lighter engine:** key lock is worked out ahead in small pieces instead of bursts, and mixing, EQ, filters and meters cost less. The sound of both is bit-identical.
- **Dropouts are logged** on this Mac, in ~/Library/Logs/Summit.log, so a set can be checked afterwards.
- **Fixed:** connecting a controller at the wrong moment could freeze the app.
- **Known:** separating stems while six decks play can, rarely, still cost a buffer. Key lock on or off still dips while a stem effect runs.

**Screens**
- **Popovers** (Tools, tag filter, sound path, Recordings, Live health) open in two steps, so the click never waits for their content.
- **The open tag panel** no longer redraws itself in every frame.
- **Controllers' tabs** answer at once: the other page is laid out ahead, and the change comes a frame after the button.
- **Sorting Songs by date added** prepares the list at its final size, so its rows are drawn once.
- **Long lists:** the store of prepared row texts is renewed bit by bit; emptying it at once took about 8 ms.

## Release 34 · 2026-12-23 · 1bb9ed1e

- **Lighting opens and switches on without a late frame:** the stage keeps one canvas for demo, live and pixels instead of making a new one, and the timeline wakes a moment after the switch.
- **2 ↔ 4 decks** is spread over a few frames, and the other layout is drawn once ahead, so the first switch is as quick as the rest.
- **⌘K:** the first opening after launch fits in one frame.
- **Everywhere:** quicker drawing of icons and labels; Library's and Lighting's panels no longer recheck every text when you come back to them.
- **Lag check:** it now times Summit alone (the test's own markers and searches had been counted). It is stricter too: no excused screens any more, and at most three single late frames in 258 checks instead of five.

## Release 33 · 2026-12-23 · 98e4517c
- **Fixed: clicking a song in Library › Songs did nothing (release 32).** The second table, kept ready so that sorting is quick, could lie on top of the one you see and catch the click. The check now makes sure that a clicked song is really selected.
- **Hidden screens take no clicks:** a click on an empty spot can't reach a screen you don't see.
- **Library's and Perform's tag filter opens at once:** it used to freeze the screen for about 200 ms every time you opened it.
- **Closing and opening the sidebar is smooth:** the screen is laid out once and slides. Before, it was laid out again on every step of the slide.
- **Lighting's tabs don't stutter:** Light shows, Pixel bars, Rig and Videos used to drop up to five frames the first time you opened them. Their files are read in the background and the panels come in over a few frames.
- **Screens you can't see stay out of the way:** one click could redraw up to 300 buttons and rows on hidden screens. They now wait until you pause, and are up to date when you go there.
- **Switching screens is lighter:** every switch had macOS rebuild the whole window, hidden screens included. The old screen now simply drops underneath, so a switch to Lighting takes less than half the processor time.
- **Moving between screens after using the sidebar:** closing or opening it made every hidden screen redraw itself, so the next screen you opened was slow to appear. Perform now redraws about 30 buttons instead of about 120.
- **Lighting off, low and high:** the buttons answer first and the stage follows a frame later, so the click no longer drops a frame.
- **Typing in Perform's search is quicker:** a letter takes about 2 ms instead of 4 to 9.
- **Small popovers open smoothly:** Recordings, Live health, Tools and the sound path answer the click first and come in over the next few frames.
- **Sorting Songs:** the new order is drawn before it is shown.
- **The lag check covers more:** it now also clicks the sidebar button, every Lighting tab, the Settings list and the popover buttons, and checks that each click did something.
- **Known:** a few of the 257 checked clicks can still show one frame late, most often the first switch to Controllers or Lighting. The check names them, and fails a release with more than five or with anything longer.

## Release 32 · 2026-12-23 · 567f595
- **Tag panel opens without a hitch:** opening it in Library used to freeze the screen for about 90 ms the first time. It now opens and closes without dropping a frame in Library, Liked and Playlists.
- **Library's Songs tab opens at once:** the first click used to freeze for about 75 ms.
- **Sorting Songs is smooth:** the new order is worked out in the background, and switching to or from Added keeps both tables ready.
- **Switching between 2 and 4 decks is smooth:** every switch used to drop one to four frames, because the decks, the effects strip, the song list and the hidden Lighting screen all changed in the same frame. The decks now move first and the rest follows within a few hundredths of a second. The old check never caught this: it switched while decks C and D were playing, which Summit refuses. It now measures the real switch.
- **⌘K and ⌘T open at once:** both are native now and built ahead, so the first open takes about 4 ms instead of 21 ms.
- **Picking songs with the tag panel open:** only the boxes that change are redrawn, not the whole list of tags.
- **Column widths in Perform:** Summit saves a width only when you drag it, not each time the list changes size.
- **Lighter lists:** each row in the song and playlist lists takes half the graphics memory it did on the built-in display, and a full screen of rows redraws in small steps.

## Release 31 · 2026-12-23 · 512c842
- **Decks count from the real beat 1:** beat marks, sync, quantize and loops now start from the track's first beat instead of 0:00, so they line up with the music on many more tracks. One skipped beat in the analysis no longer throws off a whole song.
- **Use rekordbox's beat grids:** Playlists › Beat grids takes the grids and first beats from your rekordbox collection export. You see what would change first, and one Undo takes it all back.
- **Beat 1 Checks:** go through the tracks whose tempo or first beat is uncertain, or where rekordbox and Summit disagree, with one key per track. Decks show "STATIC?" until a grid is confirmed.
- **Matched loudness and clean overlaps:** tracks load at matched loudness, and a look-ahead limiter keeps two loud tracks from distorting. Each deck has a TRIM knob that shows its gain (double-click for automatic). Both can be switched off in Settings › Audio output.
- **On time with key lock:** rolls, loops and hot cues start and stop on time without a dip, rolls shorter than a beat work on synced decks, instant doubles keep muted stems muted, and many decks jumping at once no longer risks a dropout.
- **What you see matches what you hear:** waveforms and lights allow for the output's delay (Bluetooth, for example).
- **Perform tells you what's coming:** each deck shows its section and the bars until the next one. Next lists tracks that feel like the one playing, from your own tags and pairs, and tracks already played tonight are ticked and dimmed.
- **Safer mid-set:** Stop audio and REC ask before they stop, the on-screen Eject refuses on a playing deck, and deleted memory cues can be undone. Hold a playing deck's waveform to hold the music; let go and it plays on.
- **Controllers work from any screen:** browse and LOAD work while another screen is showing, and Summit says what it loaded and where.
- **Sound output falls back:** if the output you picked won't open, Summit plays on the system output, tells you, and moves back when it opens. With no track loaded it lets go of the sound output.
- **Typing and clicking cost less everywhere:** screens kept ready in the background no longer add work to every key and click, and the first key you type after launch is as quick as the rest. Filtering the Library with songs selected no longer drops a frame. Neither does right-clicking a song in Playlists.
- **Less work while playing:** all waveforms are drawn in one pass and running numbers (time, tempo, loudness) are ready-made, so Perform does a little over half as much processor work per frame as before with 4 decks. The engine wakes up less than half as often, and Summit stops drawing when its window can't be seen. Waveforms scroll evenly between pixels.
- **Vocal coloring always shows:** a deck could be missing its vocal tint until the next launch.
- **No freeze on a busy Mac:** the screen never waits for the audio or lighting thread in the middle of an update.
- **Lights hit harder:** the whole rig lands on the drop in one color, builds climb with the riser, lights go black on stops, and Groove lock plays the track's own kick and bass. There are more color schemes, including Laser green and Ice cyan. Saved shows keep their old look until you generate them again.
- **Flash limit:** 3 or 5 flashes a second, or no limit, on the Lighting toolbar. It applies to saved shows right away. It lowers the risk for photosensitive people but can't rule it out.
- **Your rig, your way:** the new Rig tab places and aims lights and fixes DMX addresses, Check lights steps through them one at a time, and "Restore original" brings back the rig you started with. Shows fit other rigs too.
- **Lights stay on:** stopping Perform's audio holds a steady look instead of going dark, and Lighting and Perform say so when the lights lose their output, with a Reopen button.
- **Find anything with ⌘K:** any command, setting or playlist, by typing a few letters. Settings has a section list and a find field.
- **Ready for the gig:** Pre-Gig Check (⇧⌘G) looks at sound, controller, lights, power and disk. Tonight's Set checks a playlist and prepares what's missing. Live mode warns you quietly if power or the controller drops.
- **Playlists and Library:** Set check finds tempo jumps and repeats, and suggests songs that bridge a jump. Type 124-128 or 8A in the Library filter for a tempo range or a key. Playlists fill right away, and "Play from here" plays the order you see. Perform's song list follows your search while you type, selecting a song in a very large library no longer stutters, and Lighting and Liked open complete.
- **Sturdier undo:** undo keeps working after you delete a playlist and bring it back, after quick repeated ⌘Z, and in the grid editor without losing cues a deck saved meanwhile.
- **Launch in smaller steps:** Perform's screen, the effects strip, the undo popup and the lists warm up piece by piece, so startup work doesn't hold up the screen.
- **Easier to read:** small gray text, cue pad labels, map labels and the stage preview are clearer, and the mixer's level line no longer reaches into the decks.

## Release 30 · 2026-12-21 · d718871
- **No hitch at launch:** Perform's track list used to sort the whole library on the main thread when it first appeared (11.6 ms, a dropped frame); its first rows are now worked out in the background (2.4–2.9 ms), and the launch check counts this step so it can't come back.
- **Perform opens without a hitch:** when Summit launches on Perform, the screen used to be built in one 72 ms block. It is now built in short pieces behind the loading screen, and the audio engine, the output-device watcher and your saved controller maps start off the main thread, so showing the screen takes about 1 ms.
- **First right-click is instant:** the track menu's first build (21 ms, all at once at launch) is now done in small idle steps, and the first toast's warm-up is split in two.
- **Sorting and searching never stall:** Perform's track list re-sorts and filters in the background every time, not only the first (a 4,000-track re-sort was 8 ms on the main thread). A new test checks that the rows arrive within a frame or two, in the right order, that fast typing never shows an older result, and that your selection is kept.
- **Every launch step is counted:** the launch check now also times warm-ups and other work that used to run outside it. The biggest launch block went from 72 ms to about 5 ms; a few cold first-use steps still land at 4–5.5 ms when the machine is busy, against the 4 ms target.
- **Steadier timing checks:** the Lighting bar check measures with the processor at its working speed, as during a gig (it swung between 6 and 11 ms on the same code when the processor had slowed down between steps).

## Release 29 · 2026-12-21 · cec84d6
- **Native, lag-free UI:** the screens you use most (Perform, Library, Liked, Playlists, Search, Map, Lighting, Controllers and the app shell) are now built on AppKit with native menus and native text fields; the look is unchanged. A proof suite measures 95 scenarios (switching screens, scrolling long lists and menus, typing in every search field, opening context menus) against the display's real refresh: 0 of 95 drop a frame.
- **Instant screen switches:** screens stay ready behind the scenes instead of being rebuilt or resized, so switching between them takes about 6–10 ms instead of 15–30. Lists keep their rows while hidden, and the work to get each screen ready is done in small slices after launch (window up in about 145 ms).
- **Smooth scrolling everywhere:** library, playlist and browser rows are drawn in one pass; a 300-playlist list and 100,000-track libraries scroll without dropped frames.
- **Downloads page removed.**
- **Accessibility:** screens you aren't looking at no longer leak into VoiceOver or keyboard focus.
- **Silent, sturdier tests:** test runs can't reach the audio hardware or play the "invalid" sound, and a test that used to end the whole run early now finishes.

## Release 28 · 2026-12-21 · a5315aa
- **Choose where sound goes:** click the output name in Perform's top bar (or Settings › Audio output) to pick a device. "Headphone mix" plays master and cue together on one pair (headphones or speakers on the Mac); "Controller" puts master on one pair and your headphone cue on another, so headphones plugged into a controller work. The DDJ-FLX10 is recognized and set to master 1–2, phones 3–4; other 4+ channel devices get pair pickers.
- **Plug in and play:** a known controller is picked automatically when you plug it in (with Undo; switch it off in Settings). If the chosen device is unplugged, the decks keep playing on the Mac and Summit says so, then returns to the device when it's back.
- **Normal player output:** Library, Liked and Playlists can play on the system default, the same device as Perform, or one you pick (always that device's first two outputs; on the FLX10 that's master).

## Release 27 · 2026-12-21 · a0ae2d7
- **The normal player plays again:** with Perform's audio off, pressing play anywhere (Library, Liked, Playlists, the player bar) no longer gets paused at once with "The decks are live, so the normal player was paused". Perform stays alive behind other screens, and its "decks win" rule fired even with its audio off. The normal player is now paused only while Perform's audio is actually on.
- **A test for it:** the real app window, with Perform kept alive and its audio stopped, plays music on Library, Liked, Playlists, Perform, Lighting and Settings and checks it keeps playing with no "decks are live" message. It fails on release 26 and passes now; the opposite rule (live decks pause the normal player) is tested too.
- **Tests are silent:** an audio-engine test opened, reopened and closed the real speakers (clicks, and a quiet tone at master volume) whenever the engine suite ran; it's now opt-in at volume 0, and every test process runs the engine with no audio output. UI tests never start the audio hardware at all (the normal player's playback is simulated there, Perform always uses its silent engine, and a test checks the process never ran audio output), and they swallow macOS's "invalid action" sound.

## Release 26 · 2026-12-20 · d562ddb
- **Controller moves land on the exact sample:** every MIDI input (controllers, MIDI learn, the DDJ-FLX10 and XDJ-AZ maps) carries its arrival time, and the engine applies jog, fader and EQ moves at that sample inside the buffer instead of at the next buffer edge (timing jitter: up to 124 samples → 0).
- **Screen never waits on the engine:** the engine state the screen reads is published lock-free, so loading a track can't stall drawing (worst read 16 ms → 0.17 ms).
- **Perform holds 120 fps with everything on:** 4 decks playing with key lock, sync, EQ/filter sweeps, stem FX, Beat FX, colour FX and lighting: the main thread dropped from 99 % to about 30 %, and 111–118 of 120 frames a second land on time. Synced decks no longer redraw everything 120 times a second, each deck redraws on its own, the EQ/filter knobs are drawn by the frame loop and sweeping them no longer re-lays out the window (40 → 14 layouts/s), the FX strip remembers which row fits (same look; long readouts drop their unit instead of running into each other).
- **Waveforms:** zoom levels are prepared once per track off the screen and audio threads; each waveform draws on its own queue.
- **100,000-track libraries:** Library, Search, the Perform browser and Lighting sort, filter, search and switch without stalls at 100k tracks (e.g. browser key sort 2.3 s → 56 ms on the main thread, first filter keystroke 97 → 6 ms, Lighting revisit 2.2 s → 0.23 s); stale results are dropped and the last list stays up while a new one is computed.
- **Analysis really is in the background:** a bug kept analysis workers at normal priority next to the UI; they now run at background priority.
- **Audio engine hardening:** denormal flush-to-zero during rendering, Apple-Silicon-tuned build, hand-vectorized reverb and resampler, a sine approximation with a stated error bound, the key-lock library built without exceptions, a sound regression suite (26 renders must stay bit-exact or within 0.01 dB), a zipper-noise test for every control, and a 128-frame minimum buffer at 96 kHz (with a note under Buffer in the output info) so 8 key-locked decks never drop out.
- **Memory budget:** 8 decks of 6-minute tracks with stems use 2.7 GB (whole tracks stay in memory so cues, loops and jumps never wait on disk); a test holds it under 3 GB.
- **Lighting screen stays smooth with everything on:** the status line's µs readout and the rig strip's deck weights no longer re-lay out the window 4 times a second (stalls of 24–55 ms: 10–11 every 3 s → 0–1); long track titles in the browser show in full on hover.

## Release 25 · 2026-12-20 · 4baeb85
- **Built for big rigs:** the audio engine and lighting now run up to 8 decks (the app still shows 2 or 4). At full worst-case load on all 8 (stems, key lock, sync, EQ and filter moving, colour FX, reverb, echo and pad FX) an audio cycle takes 0.2 ms on average and 0.28 ms in the worst 1 %: about a tenth of the real-time limit. Key lock spreads its heavy work across decks so their bursts never land together (no added latency). The audio thread never allocates memory or waits on a lock, and tests now guard that.
- **Lighting output is real-time:** DMX frames run at audio-thread priority with no allocations or waiting; timing jitter under full load dropped from 4.6 ms to 0.03 ms. Theme switches and CDJ (Pro DJ Link) following no longer do any slow work on the lighting thread. A 70 ms screen hitch while Beat FX ran on the Lighting screen is gone.
- **Faster screens:** coming back to Perform keeps it alive instead of rebuilding it (about half the time it used to take), and the 2↔4 deck switch is about twice as fast. Sorting and typing in very large libraries run in the background.
- **Background work stays in the background:** analysis and stem separation run at background priority, and batch stem separation waits while a deck is playing ("waits for decks"); a deck's own Prepare stems still runs.
- **Reliable tests, faster releases:** each UI test run gets its own private settings and the suite runs in parallel (about 5 minutes instead of 13); a freeze detector checks every screen.
- **Light show sheet keeps its size:** clicking an option or dragging a slider no longer shrinks it a step at a time (it measured itself instead of the window behind it).
- **Red is red:** builds before a drop no longer fade the theme's colour toward white (Blood red went salmon-pink), build strobes are pure white, and the stage preview keeps saturated colours (crimson showed magenta, Congo blue showed lavender). Regenerate older shows to pick up the lights part.

## Release 24 · 2026-12-20 · 78a6ade
- **Colour sets for the night:** on the Lighting toolbar, Colours picks a set and each chip is a theme (⌥⌘1–6): say green for the first half hour, then blue, then red. A theme change fades over 2 bars and never goes dark; white is always allowed for strobes and hits. Each theme's version of a show is made ahead of time, so switching costs nothing while you play. "Edit colour sets…" builds your own; the Generate sheet can generate with a set. With no set chosen, the lights are exactly as before.
- **Pixel effects Off means off:** the bars stay one colour per bar, with no per-pixel sweeps (regenerate a show to get it).
- **Effects guide:** Help › Effects Guide explains what each effect does and which setting controls it; click a block or motif in the timeline's Why line to jump to its entry.
- **Accent punctuation is off by default,** and the side tabs show light show progress again.
- **Lighting layout:** the show timeline stays in its column, long block lists fold into "+N", the status line stays on one line, track numbers 10+ show in full, and the Regenerate sheet no longer changes size while you drag a slider. Building blocks load again.
- **Grid & cues rebuilt:** opening a track never changes it. Eight hot cue pads (1–8, rekordbox A–H): click empty to set, click set to jump. Memory cues and loops have their own list, Summit's automatic cues are marked Auto, the waveform is a normal size, and you can revert to the rekordbox grid.
- **Toasts** no longer sit over the deck strip, and long hints shorten instead of ending in "…".
- **Tag panel:** ⌥⌘T (or the tag button in Library and playlist headers) opens checkboxes for every tag on the right, grouped by category. Tick to tag the selected tracks; with several selected a dash means some have it. Type to filter, Return creates a new tag. Each click is one ⌘Z.
- **Lighting settings, simpler:** the Generate sheet has five feels, one Busy slider, a Flash slider, one Colours picker and one Auto/On/Off row per effect (Chases, Pulses, Sweeps & moves, Along the bars, Builds, Blackout before drop, Accents, Big moments) with a live rig preview. Right-click the timeline › "Why is this here?" names the effect and can leave it out. Your saved settings were reset once to Club with every effect on Auto (Undo in the toast); saved shows are untouched.
- **Similar songs for a brand-new track** wait in place ("Summit is still listening to this track") and fill in by themselves instead of showing an error.

## Release 23 · 2026-12-20 · 700122f
- **Bulk light shows listen to the music:** when you generate shows for more than a few tracks, Summit makes them straight away as before, then runs a "listening pass" in the background with the section model and remakes each show with its sections. A bar under Light shows says how far it has got and how long is left, with a stop button; it pauses while a deck plays and never touches a show you've edited. Each track is listened to once. On 45 rock, pop and hip-hop test tracks, choruses lit on the right beat go from 54% to 71%.
- **The last chorus is the biggest:** in songs, the final chorus (or the return after the bridge) gets the full look; earlier choruses sit a step lower so the end lands harder.
- **Half-tempo songs:** a slow-stored song with a clear backbeat at double speed is analysed at that speed for its show (your beat grid is untouched; the show note says so).

## Release 22 · 2026-12-20 · 6b5d4a8
- **Tag anything, instantly:** select any number of tracks anywhere (Library, Search, Playlists, Perform and Lighting browsers, Map, Tree, Downloads, deck titles), right-click › Add Tag or Remove Tag. Changes apply at once, one ⌘Z undoes the whole batch, and a short toast confirms it. ⌘T opens a type-to-filter tag palette. Your rekordbox My Tags are in: your beat words under Groove, your sound words under Sound.
- **Filter the Library by tags and BPM:** the TAGS menu next to Filter includes or excludes tags (any or all) and sets a BPM range, with ±4/±8 around a tempo and optional half/double-time; active filters show as chips. A Tags column shows each track's tags, and Grouped sorts the list by a category.
- **Manage tags in Settings › Tags:** rename, recolour, move, merge and delete, all undoable.
- **Choruses lit on the beat in rock and pop:** sections now find choruses by how full the band gets, not just by loudness, so loud flat masters (rock, pop-punk) stop calling choruses "verse". Bar lines follow the backbeat. On 45 test tracks, choruses lit on the right beat went from 43% to 54% without stems. Regenerate a track's show to get it (Paramore "Miracle" now hits all three choruses).
- **Fewer crashes:** quitting while a model loads no longer crashes, a MIDI controller error can't stop the app mid-set, odd values in the library (huge numbers, broken BPM) are handled, and the grid editor's audition comes back after an audio device change. A new test switches screens hundreds of times to keep Map and friends crash-free.
- **Show videos never hang in "finishing":** a failed export now stops with its reason, and Try again re-renders it.
- **English only:** the Japanese interface is gone.
- **Mixer labels:** MASTER no longer wraps in the 4-deck mixer.

## Release 21 · 2026-12-19 · 704a07c
- **Map no longer crashes** when you switch to it a second time or after full screen.
- **Show videos heal themselves:** each rendered piece is checked before it counts, and Try again re-renders only the damaged pieces (the "Mux: chunk 40 unreadable" failure). Failed videos explain what went wrong in plain words.
- **Downloads hands new tracks to the right Apple Music folder:** the "Automatically Add to Music" folder is read from Apple Music's own settings and shown in Options; Send is disabled with a clear message if the folder is missing. Find opens in place under its track, buttons look like buttons, and Ignored tracks are easy to restore.
- **Lighting never jumps:** the toolbar stays on one row at every full-screen size, and switching 2/4 decks or Off/Low/High no longer moves the decks, crossfader or toolbar. The stage keeps the whole rig in view, the Videos tab drops controls that did nothing there, and the divider resets properly.
- **Perform fits full screen:** the Controller panel stays closed until a controller is connected, the track list keeps at least six rows with its labels, search and GENRE/TIME columns visible (also in Lighting's track list), and KEY LOCK and RANGE are always on the decks.
- **Library and Settings:** a button brings the sidebar back after you hide it, and its width is capped; track tables no longer clip the TIME column; Tree fits the screen when it opens; Settings uses the full width; the analysis counts agree everywhere; Settings no longer gets stuck on "Can't reach summit.invalid."
- **Controllers:** tabs line up, the monitor shows function names instead of internal ids, and the hints are whole.

## Release 20 · 2026-12-19 · 5023b4f
- **Opens in full screen:** Summit always launches full screen, and every main screen is checked at full-screen sizes from 1352 to 2560 wide.
- **Smooth waveforms:** deck waveforms and times now update at the display's full frame rate instead of stuttering; the Lighting timeline playhead moves smoothly too.
- **Much lower CPU when idle:** Perform with paused decks went from about 50–80% CPU to about 5%, Settings from 17% to under 4%, and every other screen sits near 1%. Playing two decks dropped from about 106% to about 33%.
- **Lighting panel drag no longer shifts the decks:** widening the right-hand panel stops where the stage still fits, so the deck strip and crossfader stay put.
- **Lighting Off / Low / High:** one control on the Lighting page. Low is the same show turned down — same colours, motifs and sections, but softer level, no strobe or white flashes, calmer slower motion, swelling builds and drops that lift instead of hit. Both are made together, and switching mid-mix blends over two beats. High is today's show, unchanged.
- **Lights follow the mix, no crossfader needed:** on up to 4 decks, Summit works out which track leads the look and hands over at the bass swap (snapped to the beat, no flicker). The incoming track takes over part of the rig during the blend without the room ever dropping, and loop, sample and acapella decks add pulses in the lead's colours. Works the same with any controller.
- **Deck roles and Hold:** deck headers show LEAD / BLEND / LAYER / OFF (click to override); the Lighting page shows the lead and blend for decks A–D and a Hold button. Follow can still be set to Faders (the old crossfader behaviour). Pro DJ Link players light all 4 decks; none are reserved.
- **Downloads page:** see what's in your Bandcamp purchases and wishlist (and pasted SoundCloud links) that isn't in your library. Open a purchase, save the zip, and Summit unpacks it; clean up names and playlists; then Send to Apple Music: it imports, adds the tracks to Apple Music playlists (e.g. "BC · Purchases") and analyses them. "Find" searches Bandcamp and adds a match to your wishlist; Beatport opens a search. Sign-ins live in the Keychain. SoundCloud likes and playlists need an Artist Pro app key (Set up explains).
- **Show videos framed from the front:** close-ups and odd angles are gone; builds push in slowly and cut on the drop to a wide shot low near the floor; the biggest drop gets the lowest shot, breakdowns pull back, and tracks without drops hit on their choruses.
- **Switch motion families on and off:** Sweeps, Waves and Bounce in the Generate sheet's Motion row (remembered), with single moves grouped under each. With only Waves on, waves carry the grooves and drops too.
- **Bounce is symmetric and used sparingly:** two balls of light from the centre out or the edges in, so it reads right with wedges in a U or V; only as an occasional answer move.
- **The Generate sheet scrolls as one:** Advanced is no longer squeezed into a small box; the buttons stay on screen.

## Release 19 · 2026-12-19 · 2a06942
- **Lights that move:** generated shows now use 11 motion moves across the rig instead of mostly alternating on/off: Ping-pong, Bounce, Comet, Centre out, Outside in, Wave, Pincer, Fill & drain, Call & response, Roll and Colour sweep. On/off alternation fell from about 1 bar in 4 to 1 in 15.
- **Wedges and bars as one picture:** a sweep crosses the wedges and climbs the bars, the bars answer the wedges, and a bounce on the wedges is traced on the bars. They move together twice as often (30% → 61% of lit bars).
- **Moves follow the song:** calm moves in quiet parts, a roll that speeds up through builds, big reversing moves on drops and choruses (the last drop twice as fast), and the same move each time a section repeats.
- **Generate › Motion:** Auto or Off, and a fold-out list of the moves; click one to leave it out. Off gives exactly the old show. The timeline shows which move each phrase uses.

## Release 18 · 2026-12-19 · ce02b21
- **Better section breakdowns for every genre:** a new **Auto** mode combines Summit's analysis, a second audio segmenter and the All-In-One structure model, bar by bar. Songs now get intro / verse / chorus / bridge / outro instead of drops (Heads Carolina, Tails California), and club tracks keep their builds and drops. Lighting cost on the 42 checked tracks fell 7.7 → 3.2 per minute.
- **Builds and drops land closer:** peak entries within a beat 76% → 91%; build lights inside a peak 27 s → 2 s (Don't You Want Me choruses 2 bars earlier; Tunes Since '89 drops back on the beat).
- **Settings › Sections:** Auto, Analysis (no model) or Model. The model runs when a track is loaded on a deck or in a show, never during playback, and falls back to the analysis if it fails.
- **Why each section looks the way it does:** the Grid editor and the lighting timeline show the method and confidence ("Analysis + model 78%").
- Section analysis re-runs once across the library in the background (paused while you play), which also re-places auto cues.

## Release 17 · 2026-12-18 · 38fa69c
- **Builds end where the music comes in:** light shows check every section start against the audio and move it to the beat where the level actually steps, so a build can no longer run into the chorus (Don't You Want Me: 3.5 s overrun → on the beat).
- **Short builds get a short ramp,** and a black beat then a hit lands exactly on the entry.
- **Sync check flags older shows** ("Build timing not checked against the audio"); Realign or Realign shows regenerates them with the same variation.

## Release 16 · 2026-12-18 · 0a0d06e
- **Light shows tie drops to the audio time**, so a grid choice or edit can't move them; each show records the grid it was built on.
- **Sync check in Lighting:** each show's drops against the analysis and your hot cues, with the offset in beats, plus **Realign** (one show) and **Realign shows** (all), with undo.

## Release 15 · 2026-12-18 · 097b927
- **Beat FX:** two FX units plus PAD FX with 14 beat-synced effects (Echo, Ping Pong, Delay, Reverb, Spiral, Flanger, Phaser, Filter, Roll, Trans, Pitch, Vinyl Brake, Helix, Noise); echo and reverb tails ring out after OFF.
- **Stem FX:** aim an effect at just the vocal, drums, bass or instruments; without stems it asks you to prepare them instead of hitting the whole mix.
- **Colour FX** per channel: Filter, Sweep, Space, Dub Echo, Noise, Crush, Pitch.
- **DDJ-FLX10 mapping** for the FX section, Colour FX, PAD FX and stems pads (tested with simulated MIDI; see HARDWARE_TODO.md for the on-device checks).
- **The fidelity ledger lists active effects** in each deck's path (e.g. "FX2 ROLL (stem FX: drums)").
- **Drops land on the drop:** section analysis no longer counts phrases from the wrong bar (one-bar-late drops fell from 7.8% of tracks to 1.1%), and the drop section always matches the Drop 1 cue.

## Release 14 · 2026-12-18 · 52c4549
- **Mixes well with:** mark that A blends into B, with a note and exit/entry cues, from the track menu, by ⌥-dragging one track onto another, or with the **Pair** button while two decks play.
- **Pairs where you need them:** the deck header says "Pairs with A", the Perform browser has a **Pairs** filter, and paired tracks carry a link mark.
- **Suggestions from your recorded sets:** transitions you actually played show up for you to Confirm or Dismiss; nothing is added on its own.
- **Smart playlists:** nested AND / OR / NOT rules over tags, BPM, key, year, date added, play count, played tonight, liked, stems, light show, pairs, file type and lossless, readable as a sentence.
- **Live rule editor:** the match count updates as you type, select a track to see ✓/✗ on each rule, and Convert to Playlist makes a static copy; exports to rekordbox XML and USB are snapshots.
- **Vocal regions on the waveforms:** coloured bands for lead, rap, spoken and backing vocals; solid from stems, dashed when guessed from the mix; toggle with the mic button or ⌥⌘V.
- **Fidelity ledger:** a dot on each deck, with what costs audio quality right now in real numbers (stretch %, key shift, dBTP, LUFS, cutoff kHz, sample-rate chain), plus a master line and a fidelity report on every recording.

## Release 13 · 2026-12-18 · 09a9936
- **What's New window:** Help › What's New in Summit… lists every release, newest first, with a filter; the release you're running is marked.
- **Update notice:** the first launch after an update shows "Updated to Release N · See what's new", once per release.
- **Settings › About** shows the running release, with a link to the notes.

## Release 12 · 2026-12-18 · c37a9da
- **Faster show videos:** the renderer is about 3–5× faster with no visible change (haze at quarter resolution, smarter sampling). A 3.5-minute film takes about 17 minutes on a quiet Mac.
- **1080p60 is the default** for show videos; 120 fps is still an option ("Smoothest motion, takes twice as long").

## Release 11 · 2026-12-18 · 925f359
- **Accent markers:** Summit finds off-beat synth stabs, impacts, dead stops, bass drop-outs, sub drops, chord hits and more, and recognises a track's recurring signature sound.
- **Accent lane in the Grid & Cue editor**, with hover details and click-to-jump; an optional accent overlay on the Perform waveforms.
- **Accent punctuation in light shows:** a signature stab gets the same ping on its exact off-beat time, dead stops black out and impacts hit the full rig, while the track's motif keeps running.
- **Photosensitive-safe mode** for accent flashes (Generate › Advanced).

## Release 10 · 2026-12-18 · 5c1c584
- **Tweak and regenerate:** Generate keeps a show's variation, so only the setting you change differs; **New variation** rolls a fresh one.
- **Variation numbers:** shown in the sheet and the timeline; type one to get it back, or lock it.
- **Motif and Scheme locks** keep those parts through a new variation.
- **Undo (⌘Z)** restores the previous show after regenerating.

## Release 9 · 2026-12-18 · f4d54c9
- **Crash-proofing:** fixes for every crash found in the crash reports, plus about 35 more crash points guarded in Perform and Lighting.
- **Mid-set freeze fixed:** a microscopic loop could lock the audio thread.
- **The engine can't take the app down:** errors come back as messages, and a failing audio buffer plays silence instead of stopping the set.
- **Better crash recovery:** the Resume playing button stays visible, and FLAC recordings are repaired as well as WAV.
- **Background analysis pauses while a deck plays** and resumes 20 s after you stop.

## Release 8 · 2026-12-18 · 915be0e
- **Pixel bars on the 3D stage:** a hint explains when your bars are in 8-ch mode, with a one-click switch to pixel bars.
- **The stage preview follows the pixel-bar setting** even with lighting off.

## Release 7 · 2026-12-18 · 8652671
- **Wedge sweeps:** 10 beat-locked movements, including outside → in, inside → out, in-out-in, centre burst and collapse, and mirrored chases.
- **Pixel effects:** waterfall, rise, bar chase, mirrored pairs, centre-out, glitter, VU level and comet.
- **Pixel effects switch** (Auto / On / Off) in Generate, and a per-bar ↕ flip for bars mounted upside down.

## Release 6 · 2026-12-18 · 874e6e8
- **Lighting motifs:** each track gets one core motif, and every section varies it, from sparse intros to an escalated drop 2.
- **Show videos:** Lighting › Videos and "Make Show Video…" in the track menu, with a queue that pauses while you play.
- **Neural beat tracker:** better beat grids, with exact tempos on steady tracks and Settings showing which tracker is active.
- **STATIC warns in amber** when a single-tempo grid fits a track poorly.

## Release 5 · 2026-12-18 · f28b6d1
- **Rail deck controls:** grouped strips for sync, hot cues, loops and beat jump; CDJ-style blinking PLAY and CUE.
- **STATIC / DYNAMIC grids per deck,** with a phase-locked sync that follows the track's real tempo.
- **Multi-select stems:** "Prepare Stems for N Tracks", with progress and Cancel All.
- **Auto cues:** hot cue D lands on the first real drop (60% match with your own picks, up from 36%).
- **Grid edits refresh everywhere** instantly, with no reload.

## Release 4 · 2026-12-18 · 975d2d5
- **4-deck mode fixed:** every deck has hot cues, loops, beat jump, SYNC and the master crown.
- **Master handover and CDJ-style sync:** a synced deck ignores its own fader; press SYNC again to leave sync.
- **Waveform zoom:** trackpad pinch and ⌘= / ⌘−.
- **Lighting:** colour schemes retuned to professional shows, and Auto Ideas with a single Boldness knob.

## Release 3 · 2026-12-18 · 498a1a3
- **Fixed a crash** when loading a third track after switching to 4-deck mode.

## Release 2 · 2026-12-18 · a261047
- **Pixel bars** support, ALAC/AAC codec timing fixes, shift match with tuning estimates.
- **No more helper server:** everything runs inside the app; Loudness replaces the rekordbox view.

## Release 1 · 2026-12-18 · 4063eb0
- **Lighting:** auto-on, a clear Off state, real lanes in the show timeline, builds that actually lift, and better section detection.
