# Audio sync (finding the clap)

**Sync to camera sound** lines a separate recording (Zoom, Tascam, phone)
up with the camera clip it overlaps most.

1. Both files' sound is decoded to mono 8 kHz (first 3 minutes).
2. Each becomes an *onset curve*: how sharply loudness jumps, every 2.5 ms,
   minus its slow-moving average (steady noise and hum cancel out). A
   clapperboard is a tall, narrow spike.
3. The two curves are cross-correlated with an FFT over ±120 s. The best
   lag wins.
4. It's refined to the sample on rectified waveforms, so microphones wired
   with opposite polarity still match.
5. **Confidence** = how much the best match beats the runner-up at least
   50 ms away (ratio 1 → 0%, 3+ → 100%). Under 35% Film asks before moving.

The clip then moves so the two clap points line up. If that would put it
before 0:00, its head is trimmed instead.

Tests (`audiosync.rs`, `tests/engine.rs`) cover: claps in noise, positive
and negative offsets, opposite polarity, silence (low confidence), and a
real MOV (H.264 + 24-bit LPCM) against a WAV, landing within 10 ms.

Tips: one clear clap at the start, both recorders running. Long takes
with no sharp sounds (ambient only) may not sync; Film says so.
