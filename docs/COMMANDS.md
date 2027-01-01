# Command bus (Phosphor and GGUF models)

The framework for "tell Film what to do". Every change the mouse can make
goes through the same functions as these commands, so anything a person
can do, Phosphor can ask for once a model turns words into one line of JSON.

## Switching it on
Preferences → **Let Phosphor control Film**. Off by default.
Film then listens on `$XDG_RUNTIME_DIR/phosphor-film.sock`: a Unix socket,
permissions 0600 (only your user), local only. No TCP port, ever. Switching
it off removes the socket.

## Talking to it
One JSON object per line in, one reply per line out:
```
{"ok":true,"data":...}
{"ok":false,"error":"no clip with id 9"}
```
From a terminal: `phosphor-film --cmd '{"cmd":"status"}'`
From code: connect to the socket, write a line, read a line.
`{"cmd":"list_commands"}` returns the catalogue below as JSON, ready to put
in a model's prompt.

## Commands

| cmd | fields | does |
|---|---|---|
| `ping` | | `"pong"` |
| `list_commands` | | catalogue with examples |
| `status` | | clips (id, track, name, start, duration), length, playhead, canvas |
| `play` / `pause` | | |
| `seek` | `t` | move the playhead (seconds) |
| `add_media` | `path`, `track`?, `at`? | add a file (track: `"Video"`, `{"Audio":0}`…`{"Audio":3}`, `"Narration"`) |
| `cut` / `copy` / `delete` | `a`, `b`, `scope`? | range in seconds; scope defaults to all tracks (`{"scope":"all"}` or `{"scope":"one","track":{"Audio":0}}`) |
| `paste` | `at` | paste the clipboard, pushing later material right |
| `split` | `t` | split every track at t |
| `set_duration` | `id`, `seconds` | stretch a picture/title, or shorten any clip |
| `grade` | `id`, `temperature`?, `tint`?, `brightness`?, `shadows`?, `highlights`?, `contrast`?, `saturation`?, `style`?, `camera`? | style: `none`, `black_white`, `sepia`, `vintage`, `cinema`, `cold`. camera (what it was filmed in): `normal`, `v_log`, `hlg`, `s_log3` |
| `speed` | `id`, or `a` and `b`; `speed` | 0.1 to 8, for a clip or a stretch |
| `transition` | `id`, `kind` (null removes), `seconds`? | `crossfade`, `dip_black`, `slide_left`, `slide_up`, `push`, `zoom` |
| `fx` | `id`, `set` | any of `fade_in`, `fade_out`, `sound_fade_in`, `sound_fade_out`, `crop`, `rotate`, `flip_h`, `flip_v`, `zoom`, `pos`, `fill`, `opacity`, `motion`, `spatial`, `remove_voice`, `background` |
| `volume` | `id`, `volume`?, `muted`? | 0 to 2 |
| `green_screen` | `id`, `on`? | finds the screen's colour itself |
| `move_scene` / `close_gaps` | `id`, `to` / none | |
| `shape` | `width`, `height`, or neither | neither = follow the footage |
| `caption.add` / `caption.clear` | `start`, `end`, `text` / none | |
| `lut` | `id`, `path` (null removes), `strength`? | |
| `desqueeze` | `id`, `factor`, `lens_coverage`?, `footage_area`?, `crop_to_aspect`? | coverage: `"FullFrame"` / `"Super35"` |
| `desqueeze_all` | `factor`, `lens_coverage`?, `footage_area`? | same desqueeze on every video clip, and make it the project lens |
| `sync_audio` | `reference`, `other` | clap-sync `other` to the camera clip |
| `title.add` | `text`, `kind`?, `font`?, `at`?, `seconds`?, `animation`?, `over`? | `over` puts it on the picture; kind `"Card"`/`"Credits"`; returns `id` |
| `title.edit` | `id`, `text`?, `font`?, `size`? | |
| `title.animate` | `id`, `animation` | `none`, `fade`, `rise`, `drift`, `drop` |
| `export` | `path`, `preset`, `size`?, `fps`?, `srt`?, `keep_pixels`? | `{"preset":"web"}`, `{"preset":"gif"}`, `{"preset":"sound","format":"flac"}`, `{"preset":"jellyfin","hevc":true}`, `{"preset":"blu_ray_player","disc":"bd50"}`, `{"preset":"blu_ray_archive","disc":"bd25"}` |
| `save` / `open` | `path` | |
| `undo` | | |

The same commands drive Film's own assistant (docs/LOCAL-AI.md), which may
propose edits only: nothing that opens, saves, exports or plays.

## How Phosphor will use it (roadmap)
1. Phosphor sends `list_commands` once and keeps the catalogue.
2. The user says "make the title rise in and cut the first three seconds".
3. The model, constrained to this JSON (a grammar generated from the
   catalogue), emits `{"cmd":"title.animate","id":7,"animation":"rise"}` and
   `{"cmd":"cut","a":0,"b":3}`.
4. Phosphor shows what it's about to do, sends the lines, reads the replies.
   Every command is undoable with `undo`.
