// Only this processor consumes PCM. Neither delivery nor refilling depends on a page task.
class Aurestia extends AudioWorkletProcessor {
    constructor(options) {
        super();
        this.blocks = [];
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
        for (let i = 0; i < count; i++) {
            const block = this.blocks[0];
            let l = block[this.at++], r = block[this.at++];
            if (this.at === block.length) {
                this.blocks.shift();
                this.at = 0;
            }
            if (this.ramp) this.gain += (this.target - this.gain) / this.ramp--;
            if (this.fade) {
                const old = this.fade-- / this.fadeLength;
                l += (this.oldLeft - l) * old;
                r += (this.oldRight - r) * old;
            }
            this.left = l;
            this.right = r;
            left[i] = l * this.gain;
            right[i] = r * this.gain;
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
