// Procedural Web Audio sound effects for Limmat Line (zero external audio files).
export class SkateAudio {
  constructor() {
    this.ctx = null;
    this.muted = false;
    this.rollGain = null;
    this.rollFilter = null;
    this.grindGain = null;
  }

  unlock() {
    if (this.ctx) {
      if (this.ctx.state === "suspended") this.ctx.resume().catch(() => {});
      return;
    }
    const AudioCtx = window.AudioContext || window.webkitAudioContext;
    if (!AudioCtx) return;
    try {
      this.ctx = new AudioCtx();
      // Continuous white-noise buffer for rolling wheels & rail grinds.
      const len = this.ctx.sampleRate * 2;
      const buf = this.ctx.createBuffer(1, len, this.ctx.sampleRate);
      const data = buf.getChannelData(0);
      for (let i = 0; i < len; i++) data[i] = Math.random() * 2 - 1;

      const rollSrc = this.ctx.createBufferSource();
      rollSrc.buffer = buf;
      rollSrc.loop = true;
      this.rollFilter = this.ctx.createBiquadFilter();
      this.rollFilter.type = "bandpass";
      this.rollFilter.frequency.value = 180;
      this.rollFilter.Q.value = 0.8;
      this.rollGain = this.ctx.createGain();
      this.rollGain.gain.value = 0;
      rollSrc.connect(this.rollFilter).connect(this.rollGain).connect(this.ctx.destination);
      rollSrc.start();

      const grindSrc = this.ctx.createBufferSource();
      grindSrc.buffer = buf;
      grindSrc.loop = true;
      const grindFilter = this.ctx.createBiquadFilter();
      grindFilter.type = "bandpass";
      grindFilter.frequency.value = 1900;
      grindFilter.Q.value = 4.5;
      this.grindGain = this.ctx.createGain();
      this.grindGain.gain.value = 0;
      grindSrc.connect(grindFilter).connect(this.grindGain).connect(this.ctx.destination);
      grindSrc.start();
    } catch {
      this.ctx = null;
    }
  }

  setMuted(m) {
    this.muted = m;
    if (m && this.rollGain && this.grindGain) {
      this.rollGain.gain.value = 0;
      this.grindGain.gain.value = 0;
    }
  }

  updateRoll(speed, grounded, grinding, surface) {
    if (!this.ctx || !this.rollGain) return;
    const now = this.ctx.currentTime;
    if (this.muted) {
      this.rollGain.gain.setTargetAtTime(0, now, 0.04);
      this.grindGain.gain.setTargetAtTime(0, now, 0.04);
      return;
    }
    const rough = surface === "paving" || surface === "gravel" ? 1.55 : surface === "grass" ? 0.5 : 1.0;
    const targetRoll = grounded && !grinding ? Math.min(0.14, speed * 0.0085 * rough) : 0;
    this.rollFilter.frequency.setTargetAtTime(110 + speed * 24 * rough, now, 0.06);
    this.rollGain.gain.setTargetAtTime(targetRoll, now, 0.05);

    const targetGrind = grinding ? Math.min(0.16, 0.05 + speed * 0.007) : 0;
    this.grindGain.gain.setTargetAtTime(targetGrind, now, 0.03);
  }

  playOllie(power = 0.6) {
    if (!this.ctx || this.muted) return;
    const now = this.ctx.currentTime;
    const osc = this.ctx.createOscillator();
    const gain = this.ctx.createGain();
    osc.type = "triangle";
    osc.frequency.setValueAtTime(140 + power * 70, now);
    osc.frequency.exponentialRampToValueAtTime(52, now + 0.09);
    gain.gain.setValueAtTime(0.22, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.11);
    osc.connect(gain).connect(this.ctx.destination);
    osc.start(now);
    osc.stop(now + 0.12);
  }

  playTrick() {
    if (!this.ctx || this.muted) return;
    const now = this.ctx.currentTime;
    const osc = this.ctx.createOscillator();
    const gain = this.ctx.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(320, now);
    osc.frequency.exponentialRampToValueAtTime(680, now + 0.12);
    gain.gain.setValueAtTime(0.10, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.14);
    osc.connect(gain).connect(this.ctx.destination);
    osc.start(now);
    osc.stop(now + 0.15);
  }

  playLand(big = false) {
    if (!this.ctx || this.muted) return;
    const now = this.ctx.currentTime;
    const osc = this.ctx.createOscillator();
    const gain = this.ctx.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(big ? 110 : 85, now);
    osc.frequency.exponentialRampToValueAtTime(34, now + 0.12);
    gain.gain.setValueAtTime(big ? 0.28 : 0.16, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.14);
    osc.connect(gain).connect(this.ctx.destination);
    osc.start(now);
    osc.stop(now + 0.15);
  }

  playRing(combo = 1) {
    if (!this.ctx || this.muted) return;
    const now = this.ctx.currentTime;
    const base = 523.25 * Math.pow(1.06, Math.min(combo, 10));
    for (const [i, mult] of [1, 1.25, 1.5].entries()) {
      const osc = this.ctx.createOscillator();
      const gain = this.ctx.createGain();
      osc.type = "triangle";
      osc.frequency.setValueAtTime(base * mult, now + i * 0.045);
      gain.gain.setValueAtTime(0.12, now + i * 0.045);
      gain.gain.exponentialRampToValueAtTime(0.001, now + i * 0.045 + 0.22);
      osc.connect(gain).connect(this.ctx.destination);
      osc.start(now + i * 0.045);
      osc.stop(now + i * 0.045 + 0.24);
    }
  }

  playBail() {
    if (!this.ctx || this.muted) return;
    const now = this.ctx.currentTime;
    const osc = this.ctx.createOscillator();
    const gain = this.ctx.createGain();
    osc.type = "sawtooth";
    osc.frequency.setValueAtTime(160, now);
    osc.frequency.exponentialRampToValueAtTime(42, now + 0.28);
    gain.gain.setValueAtTime(0.16, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.30);
    osc.connect(gain).connect(this.ctx.destination);
    osc.start(now);
    osc.stop(now + 0.32);
  }
}
