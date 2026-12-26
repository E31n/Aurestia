// Only this processor consumes PCM. Neither delivery nor refilling depends on a page task.
class Aurestia extends AudioWorkletProcessor {
    constructor(options) {
        super();
        this.blocks = [];
        this.effects = [];
        this.effectAt = 0;
        this.credit = ["effect"];
        this.at = this.have = this.played = this.missing = 0;
        this.report = [0, 0];
        this.monitor = null;
        this.quanta = 0;
        this.gain = this.target = 1;
        this.ramp = this.fade = 0;
        this.fadeLength = Math.max(1, Math.round(sampleRate / 200));
        this.left = this.right = this.oldLeft = this.oldRight = 0;
        this.port.onmessage = ({data}) => {
            if (data.feed) {
                this.feed = data.feed;
                this.feed.onmessage = event => this.take(event.data);
            }
            if (data.gain !== undefined) this.volume(data.gain);
            if (data.monitor) this.monitor = {played: 0, missing: 0, ahead: 0, last: 0};
        };
        // Offline contexts can run to completion before a single port delivery.
        const samples = options.processorOptions?.samples;
        if (samples) this.take([1, samples]);
    }

    volume(value) {
        if (value === this.target) return;
        this.target = value;
        this.ramp = Math.max(1, Math.round(sampleRate / 50));
        if (!this.played && !this.effects.length) {
            this.gain = value;
            this.ramp = 0;
        }
    }

    clear(generation) {
        this.blocks.length = 0;
        this.have = this.at = this.played = this.fade = 0;
        this.report[0] = generation;
        this.report[1] = 0;
    }

    take([key, value]) {
        if (key === "gain") {
            this.volume(value);
        } else if (key === "effect") {
            this.effects.push(value);
        } else if (key === "start") {
            this.clear(value);
            this.feed.postMessage(this.report);
        } else if (key === "stop") {
            this.clear(0);
        } else {
            // FIFO from one producer. A new generation and its first samples arrive atomically.
            if (key !== this.report[0]) {
                const blend = this.played > 0;
                this.clear(key);
                if (blend) {
                    this.oldLeft = this.left;
                    this.oldRight = this.right;
                    this.fade = this.fadeLength;
                }
            }
            this.blocks.push(value);
            this.have += value.length / 2;
        }
    }

    process(inputs, outputs) {
        const left = outputs[0][0], right = outputs[0][1];
        const count = Math.min(left.length, this.have);
        for (let i = 0; i < left.length && (i < count || this.effects.length); i++) {
            let l = 0, r = 0;
            if (i < count) {
                const block = this.blocks[0];
                l = block[this.at++];
                r = block[this.at++];
                if (!Number.isFinite(l)) l = 0;
                if (!Number.isFinite(r)) r = 0;
                if (this.at === block.length) {
                    this.blocks.shift();
                    this.at = 0;
                }
            }
            if (this.ramp) this.gain += (this.target - this.gain) / this.ramp--;
            if (this.fade) {
                const old = this.fade-- / this.fadeLength;
                l += (this.oldLeft - l) * old;
                r += (this.oldRight - r) * old;
            }
            this.left = l;
            this.right = r;
            if (this.effects.length) {
                const effect = this.effects[0];
                l += effect[this.effectAt++];
                r += effect[this.effectAt++];
                if (this.effectAt === effect.length) {
                    this.effects.shift();
                    this.effectAt = 0;
                    this.feed.postMessage(this.credit);
                }
            }
            // Only the final overlay can take already-limited music above -1 dBFS.
            const peak = Math.max(Math.abs(l), Math.abs(r));
            const gain = Math.min(this.gain, 0.8912509 / peak);
            left[i] = l * gain;
            right[i] = r * gain;
        }
        this.have -= count;
        this.played += count;
        if (this.played) this.missing += left.length - count;
        // Web Audio zeroes unfilled frames. Report consumption, including partial quanta, in this generation only.
        if (++this.quanta % 4 === 0 && this.played) {
            this.report[1] = this.played;
            if (this.feed) this.feed.postMessage(this.report);
            if (this.monitor) {
                this.monitor.played = this.played;
                this.monitor.ahead = this.have;
                this.monitor.missing = this.missing;
                this.monitor.last = left[left.length - 1];
                this.port.postMessage(this.monitor);
            }
        }
        return true;
    }
}

registerProcessor("aurestia", Aurestia);
