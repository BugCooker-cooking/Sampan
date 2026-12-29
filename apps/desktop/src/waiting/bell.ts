// Made on the spot. Nothing is recorded or loaded.

let context: AudioContext | undefined;

/** Two soft strokes on a small bell: the agent has stopped. */
export function ring(): void {
  // Browsers only let a page make sounds after somebody has clicked or typed.
  const audio = (context ??= new AudioContext());
  if (audio.state === "suspended") void audio.resume();
  for (const [at, pitch] of [[0, 659.25], [0.17, 987.77]] as const) {
    for (const [ratio, loudness, length] of [[1, 0.07, 1.8], [2.76, 0.018, 0.7]] as const) {
      const tone = new OscillatorNode(audio, { frequency: pitch * ratio });
      const level = new GainNode(audio, { gain: 0 });
      const from = audio.currentTime + 0.03 + at;
      level.gain.setValueAtTime(0, from);
      level.gain.linearRampToValueAtTime(loudness, from + 0.008);
      level.gain.exponentialRampToValueAtTime(0.0001, from + length);
      tone.connect(level).connect(audio.destination);
      tone.start(from);
      tone.stop(from + length);
    }
  }
}
