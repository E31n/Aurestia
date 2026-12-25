// Plays finished stereo samples that the worker sends through a port of its own, so a busy page changes nothing.
// It checks the test tone and then writes silence: nobody wants to hear a sine for a minute.
const STEP = 0.5 * 2 * Math.PI * 440 / sampleRate * 1.02;

class Player extends AudioWorkletProcessor {
  constructor() {
    super();
    this.blocks = [];
    this.at = 0;
    this.have = 0;
    this.got = 0;
    this.generation = 0;
    this.playing = false;
    this.fresh = true;
    this.starved = false;
    this.last = null;
    this.acted = [];
    this.quanta = 0;
    this.count = { played: 0, gaps: 0, missing: 0, jumps: 0, least: Infinity };
    this.port.onmessage = (event) => {
      this.feed = event.data;
      this.feed.onmessage = (message) => this.take(message.data);
      this.tell();
    };
  }

  take(message) {
    if (message.samples) {
      if (message.generation === this.generation) {
        const samples = new Float32Array(message.samples);
        this.blocks.push(samples);
        this.have += samples.length / 2;
        this.got += samples.length / 2;
      }
      return;
    }
    if (message.play !== undefined) this.playing = message.play;
    if (message.generation !== undefined) {
      this.generation = message.generation;
      this.blocks = [];
      this.at = 0;
      this.have = 0;
      this.got = 0;
      this.fresh = true;
    }
    this.acted.push({ id: message.id, seek: message.generation !== undefined });
  }

  tell(acted) {
    this.feed.postMessage({ have: this.have, got: this.got, generation: this.generation, rate: sampleRate, acted, now: Date.now(), ...this.count });
    this.count.least = Infinity;
  }

  process(_, [output]) {
    const frames = output[0].length;
    let done = 0;
    if (this.playing) {
      while (done < frames && this.blocks.length) {
        const block = this.blocks[0];
        const some = Math.min(frames - done, block.length / 2 - this.at);
        for (let i = 0; i < some; i++) {
          const value = block[(this.at + i) * 2];
          if (this.last !== null && Math.abs(value - this.last) > STEP) this.count.jumps++;
          this.last = value;
        }
        done += some;
        this.at += some;
        if (this.at === block.length / 2) {
          this.blocks.shift();
          this.at = 0;
        }
      }
      this.have -= done;
      this.count.played += done;
      if (done) this.fresh = false;
      if (done < frames && !this.fresh) {
        if (!this.starved) this.count.gaps++;
        this.starved = true;
        this.count.missing += frames - done;
        this.last = null;
      } else {
        this.starved = false;
      }
      this.count.least = Math.min(this.count.least, this.have);
    } else {
      this.last = null;
    }
    // A seek has happened once its first new sample is played, or right away while paused.
    const ready = this.acted.filter((one) => !one.seek || !this.playing || done);
    if (ready.length) {
      this.acted = this.acted.filter((one) => !ready.includes(one));
      if (ready.some((one) => one.seek)) this.last = null;
      for (const one of ready) this.tell(one.id);
    }
    if (this.feed && ++this.quanta % 8 === 0) this.tell();
    return true;
  }
}

registerProcessor("player", Player);
