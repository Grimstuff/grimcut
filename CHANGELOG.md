# Changelog

## Unreleased

- Motion keys now bake smoothly into exports at the full video frame rate (pan, scale, rotation, and hold-then-jump keys on both the main track and overlays).
- Save and open projects: File → Save project (Ctrl+Shift+S) and Save project as… save your timeline, cuts, overlays, motion keys, effects, and subtitle/audio choices to a `.grimcut` file. Open it again from File → Open… or by dropping it onto the window.
- Fixed: agent CLI and MCP exports could time out on long videos while FFmpeg kept encoding in the background, risking overlapping exports. Exports now stay alive while progress is advancing and block overlapping runs.
- Fixed: AMD AV1 exports at sizes not divisible by 64×16 (such as 1440×1080) could ship with baked-in black padding bars and an odd frame height that upload sites turned green. Grimcut now scales AMD AV1 exports to the nearest 64×16-aligned size (under 1% stretch) before encoding; other encoders are untouched.

## 0.2.19

- Fixed: the export Quality (CRF) slider did nothing on AMD (AMF) encoders, so H.264/HEVC/AV1 exports came out the same size at every setting. It now controls quality on AMD, and NVIDIA exports no longer get capped at a low bitrate.

## 0.2.18

- Fixed: when playback reached the end of a pasted clip (or a moved piece) whose next clip doesn't pick up where it left off, the playhead jumped to the spot the piece was copied from and played on from there. Playback now moves on to the next clip on the timeline, picture and sound.

## 0.2.17

- Copy and paste a timeline selection: drag a selection, press Ctrl+C (or the new Copy button), move the playhead and press Ctrl+V. If the video's audio is linked, the audio comes along and the pasted pair stays linked. A copy now stays on the clipboard, so you can paste it as many times as you like (Cut still pastes once). Before, Copy ignored a dragged selection and copied the whole clip instead, without its audio, and only one paste worked. Pasting onto existing footage puts it on the overlay (layer 2), same as a drop. Ctrl+Shift+V pastes only the audio.
- The pasted piece is selected afterwards, so Delete or Undo takes it right back off.

## 0.2.16

- Fixed: the timeline got laggy in 0.2.15 when scrubbing, trimming or stepping while paused, because every tiny move made the preview decode its exact frame. While the playhead moves, the preview now follows like before, and it lands on the exact frame as soon as the playhead stops.
- Fixed: a cut, selection or clip had to be at least 0.05s long, which is 3 frames at 60 fps, so a stray 1 or 2 frame sliver could not be cut off or deleted, and a one-frame hole was not closed. Single frames can now be sliced off, selected, deleted and collapsed, and export no longer pads a one-frame piece into its neighbour's frame.

## 0.2.15

- Fixed: when paused, the preview could show a frame 2 to 3 frames away from the playhead on 60 fps video. Stepping one frame with the arrow keys often left the picture where it was, so a cut placed by eye at a shot change ended up a couple of frames early, and the export then showed a short flash of the part you cut out. The paused preview now always shows the exact frame at the playhead, including right after you pause playback and when you step quickly.

## 0.2.14

- Chroma key: Effects → Chroma key removes a green or blue screen from a video clip. It finds the screen color in the current frame for you; click the color chip and then the screen in the preview to pick it yourself (it averages a few pixels). Range sets how much counts as screen, Soft blends the edge, Spill takes the green or blue tint off hair and skin, and Edge has Choke (shrink the edge) and Feather (soften it). The preview keys live on the GPU with the same math FFmpeg uses on export, so what you see is what you get.
- Advanced key: next to the chroma key settings, "Advanced key…" runs CorridorKey, Corridor Digital's AI keyer, on an overlay clip for hair, motion blur and see-through edges. Nothing extra ships with Grimcut: the first time, it offers to set up a private copy (PyTorch, the keyer and its model) in Grimcut's own data folder, about 3 GB with an NVIDIA GPU or about 600 MB for CPU-only, with progress and a Remove button. Your chroma key serves as its rough guide, and the result replaces the clip as a WebM with transparency (Undo brings the original back). Without an NVIDIA GPU it runs on the CPU, which is slow (seconds per frame).
- GIF export: Export → GIF… now saves the timeline as a looping GIF. Pick the width (320 to 800 px or full size) and frame rate (10, 20, 25, 33 or 50 fps: GIF times frames in whole hundredths of a second, so these are the rates that play evenly; others are rounded down to one). Each GIF frame is taken at its real time, blending the two nearest video frames when needed, so motion stays smooth instead of skipping or repeating. It builds one colour palette from the whole clip first, then dithers every frame onto it, so gradients and skin tones stay clean instead of banding. Burned-in subtitles, text and canvas layout come along; sound is dropped. A save path ending in .gif from the agent CLI or MCP exports a GIF too.

## 0.2.13

- Fixed: dragging the playhead over a video that appears more than once on the timeline (a reused or moved piece) made the playhead jump to the other copy and the preview flicker to black. The playhead now stays where you drag or click it, and playback follows the piece you are actually on.

## 0.2.12

- Fixed: switching to another audio track left the app stuck on a 23% progress bar and locked. The track now prepares in the background, and AAC, MP3, Opus, Vorbis and FLAC tracks are copied instead of re-encoded, so switching takes seconds instead of up to a minute on a long episode.

## 0.2.11

- Audio track picker: when a video has more than one audio track (for example the original language plus an English dub), an "A1" button appears next to CC. Pick a track there and the preview plays it, the waveform shows it, and the export uses it (stream copy and re-encode). Other files on the timeline keep their first track.

## 0.2.10

- Fixed: exporting some WebM (VP9) videos failed with "Invalid frame size in index" / "Conversion failed!". Grimcut forced FFmpeg's libvpx decoder on every WebM; it now does that only for WebMs that really have a transparent (alpha) layer, and if libvpx still can't read one it retries without transparency instead of failing.

## 0.2.9

- You can now cut on the exact frame even when a keyframe is a frame or two away. Step to the frame with ← / → and press S, or press Alt+S (or Alt+double-click) anywhere. Plain S and double-click after clicking or dragging still snap to a nearby keyframe so exports can stream-copy.

## 0.2.8

- Fully zoomed in, a cut (and dragging a clip edge) lands on the exact frame under the playhead instead of snapping to a nearby keyframe. At lower zoom cuts still snap to keyframes as before.

## 0.2.7

- Clicking or dragging the playhead on the timeline now lands on whole frames (using each clip's own frame rate), so fully zoomed in the seek handle steps frame by frame instead of gliding between frames.
- Fixed: exporting a cut that starts partway into a video sat at 0% for a long time (minutes on a long episode), because FFmpeg decoded everything before the cut first. It now jumps straight to the cut, so the export starts right away. Same picture, burned subtitles included.
- Fixed: an export could freeze for good if FFmpeg printed a lot of warnings.
- Fixed: exports could come out with no audio track at all while Grimcut reported a normal save (seen with long episodes cut far into the file). After every re-encode export Grimcut now checks that the file has audio when audio was expected, renders the audio on its own and adds it back if it is missing, and shows an error if it still cannot.
- The audio waveform now fills the track height. It is scaled to each source's own loud parts instead of absolute full scale, so normal-volume recordings no longer show as a thin band, and boosting a clip or region visibly grows it (about +2 dB reaches the edges). Waveforms are read at 16-bit, so quiet audio keeps its detail.

## 0.2.6

- The timeline no longer fights you over the horizontal scroll. During playback it keeps the playhead centred while following it, but as soon as you scroll, drag the scrollbar or pan, it stays where you put it. It picks the playhead up again when you press play, click to seek, or when playback reaches the middle of the view.
- Middle mouse drag pans the timeline from anywhere on it, including over clips, handles and the playhead.
- The move bar on main-track clips now sits at the bottom of the clip, so an overlay (2nd layer) above it no longer covers it. Overlay clips keep theirs at the top.

## 0.2.5

- Fixed: the "Generating thumbnails" status in the bottom bar flickered on and off while thumbnails loaded in batches. It now stays on steadily until all background work is done.

## 0.2.4

- Resizing a layer by a corner now stretches freely by default. Hold Shift to keep its aspect ratio (anchored to the opposite corner), or Alt to keep it from the center.

## 0.2.3

- Fixed: vertical phone videos opened as widescreen and looked stretched. Grimcut now reads the video's rotation flag, so the canvas, preview and export come out portrait.

## 0.2.2

- The FFmpeg download (installer, in-app prompt and dev script) always fetches the newest stable FFmpeg build instead of a pinned 8.1, so it keeps working when FFmpeg moves on. Tested with FFmpeg 9.0.

## 0.2.1

- Motion keys work the same on the overlay (2nd layer) as on the main track. The key button shows which layer it keys (1 or 2); click the little number to switch layers.
- New motion key bar: step between keys, toggle Move / Rotate / Scale per key, and pick Smooth or Hold. Keys are coloured by layer on the timeline.
- Easier to let go of a motion key: click it again, or click anywhere else on the timeline (Esc still works too).
- Fixed: an overlay could vanish after moving or resizing it (very visible with transparent webm overlays).
- Fixed: playing or scrubbing across an overlay no longer steals the selection from a clip you picked on the main track.


## 0.2.0

- New app icon in the Grim suite style.
- Check for updates in the hamburger menu. Installed copies download and install the new version, then reopen. The portable exe offers a download link instead. Grimcut never checks on its own.
- Motion keys on clips: pan, rotate and scale over time, with an optional hold-then-jump. Preview plays them; export doesn't bake them in yet.
- Export drops the source's chapter markers, so the seek bar no longer runs past the cut.
