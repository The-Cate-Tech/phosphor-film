# Captions and the assistant

Both are optional. Film works fully without a model, never downloads one, and
sends nothing anywhere.

## Captions
**Captions → Listen and write captions** mixes your film's sound, gives it to
a speech model and turns the words into captions of a readable length. Cuts,
speed changes and dubs are already in that sound, so the times fit the film.

Film looks for an engine in this order:

| Engine | Where |
|---|---|
| Phosphor's speech engine (faster-whisper) | `~/.local/share/phosphor/venv` with models in `~/.local/share/phosphor/whisper/` |
| whisper.cpp | `whisper-cli` on your PATH, with a `ggml-….bin` model in `~/.local/share/phosphor-film/whisper/` or whisper.cpp's own folder |

Phosphor doesn't have to be open. Speech models aren't GGUF files: whisper.cpp
has its own `.bin` format, and Phosphor's are folders.

Read them through before you publish. Small models mishear names, and all
models can invent words over music or silence.

## Assistant
Load a GGUF chat model. Film runs it with the llama.cpp that Phosphor
installed (`~/.local/share/phosphor/llama.cpp/`), else `llama-server` from
your PATH. **Eject** frees the memory.

- It knows your clip list, lengths and captions. It can't see or hear the
  footage, unless its `mmproj` file sits beside the model and you tick **Let
  it look at this frame**.
- It can only propose edits from a fixed list, for clips that exist. Nothing
  happens until you press **Apply**, and one Undo takes it all back.
- It can't open, save, export, delete or read files.
- Bigger models understand more. The plumbing was tested with a 0.5B model,
  which follows simple orders and misreads the rest; 7B and up is realistic.

The engine listens on 127.0.0.1 with a random port and key, and stops when
Film does, even after a crash.
