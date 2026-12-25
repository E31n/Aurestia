// Only imported by the browser test binary.
export function turn() {
    return new Promise(resolve => setTimeout(resolve, 5));
}

export async function offline(script, samples) {
    const frames = samples.length / 2;
    const context = new OfflineAudioContext(2, frames, 48000);
    const url = URL.createObjectURL(new Blob([script], {type: "text/javascript"}));
    try {
        await context.audioWorklet.addModule(url);
        // The offline thread can finish in a single turn, before any port event is delivered.
        const player = new AudioWorkletNode(context, "aurestia", {
            numberOfInputs: 0, outputChannelCount: [2], processorOptions: {samples},
        });
        player.connect(context.destination);
        const rendered = await context.startRendering();
        const result = new Float32Array(samples.length);
        result.set(rendered.getChannelData(0));
        result.set(rendered.getChannelData(1), frames);
        return result;
    } finally {
        URL.revokeObjectURL(url);
    }
}

function effectMeter(node) {
    const meter = node.context.createAnalyser();
    meter.fftSize = 8192;
    const mute = node.context.createGain();
    mute.gain.value = 0;
    node.disconnect();
    node.connect(meter).connect(mute).connect(node.context.destination);
    return meter;
}

export function observeEffects(node, feed) {
    const meter = effectMeter(node);
    const probe = {meter, signal: new Float32Array(meter.fftSize), blocks: 0};
    feed.addEventListener("message", ({data}) => {
        if (data[0] === "effect") ++probe.blocks;
    });
    return probe;
}

export function effectBlocks(probe) { return probe.blocks; }

export function effectPeak({meter, signal}) {
    meter.getFloatTimeDomainData(signal);
    let peak = 0;
    for (const sample of signal) peak = Math.max(peak, Math.abs(sample));
    return peak;
}

export async function effect(node, feed) {
    const meter = effectMeter(node);
    let timer;
    try {
        await new Promise((resolve, reject) => {
            timer = setTimeout(() => reject(new Error("no effect credit")), 3000);
            feed.onmessage = ({data}) => {
                if (data[0] !== "effect") reject(new Error("effect advanced music"));
                else resolve();
            };
            const samples = new Float32Array(2048).fill(0.5);
            feed.postMessage(["effect", samples], [samples.buffer]);
        });
        const signal = new Float32Array(meter.fftSize);
        meter.getFloatTimeDomainData(signal);
        if (!signal.some(sample => sample === 0.5)) throw new Error("missing effect before music");
    } finally {
        clearTimeout(timer);
        feed.close();
    }
}

function startWorker(module, feed, rate) {
    // Reuse the runner's compiled module, with an independent instance and memory.
    const resource = performance.getEntriesByType("resource").find(r => r.name.endsWith("_bg.wasm"));
    if (!resource) throw new Error("Missing test Wasm URL");
    const glue = resource.name.replace(/_bg\.wasm$/, ".js");
    const source = `
        import init, {Source} from ${JSON.stringify(glue)};
        self.onmessage = async ({data}) => {
            try {
                await init({module_or_path: data.module});
                const source = new Source(data.feed, data.rate);
                self.onmessage = event => source.replace(event.data);
            } catch (error) {
                self.postMessage(String(error));
            }
        };`;
    const url = URL.createObjectURL(new Blob([source], {type: "text/javascript"}));
    const worker = new Worker(url, {type: "module"});
    worker.postMessage({module, feed, rate}, [feed]);
    return {worker, url};
}

export async function live(module, node, feed, rate, mode, seconds) {
    const {worker, url} = startWorker(module, feed, rate);
    // Observe the worklet before muting the test signal at the destination.
    node.disconnect();
    const mute = node.context.createGain();
    mute.gain.value = 0;
    node.connect(mute).connect(node.context.destination);
    let timer;
    try {
        await new Promise((resolve, reject) => {
            worker.onerror = e => reject(new Error(e.message));
            worker.onmessage = e => reject(new Error(e.data));
            node.onprocessorerror = () => reject(new Error("worklet failed"));
            timer = setTimeout(() => reject(new Error("no playback progress")), (seconds + 10) * 1000);
            let start, changed, blocks = 0;
            let step = 0;
            const targets = [0.5, 0.0625, 0, -0.0625];
            node.port.onmessage = ({data}) => {
                if (!data.played) return;
                if (data.missing) return reject(new Error(`missed ${data.missing} frames`));
                if (start === undefined) {
                    if (data.ahead < rate * 0.35) return;
                    start = data.played;
                }
                if (mode === "controls") {
                    const now = performance.now();
                    if (step && step < targets.length && now - changed >= 100) {
                        return reject(new Error(`control ${step} took ${now - changed} ms`));
                    }
                    if (step === targets.length) {
                        if (data.last !== targets[3]) return reject(new Error("old signal after seek"));
                        if (now - changed > 450) resolve();
                    } else if (data.last === targets[step]) {
                        changed = now;
                        if (++step === 1) node.port.postMessage({gain: 0.125});
                        if (step === 2) worker.postMessage(0);     // pause
                        if (step === 3) worker.postMessage(-0.5);  // seek and resume
                    }
                    return;
                }
                if (data.last !== 0.5) return reject(new Error("unexpected silence"));
                if (data.played - start >= seconds * rate) {
                    if (mode === "busy" && blocks < 5) return reject(new Error("page was not busy"));
                    resolve();
                } else if (mode === "busy" && blocks < 10) {
                    ++blocks;
                    const until = performance.now() + 100;
                    while (performance.now() < until) { /* main thread is unavailable */ }
                }
            };
            node.port.postMessage({monitor: true});
        });
    } finally {
        clearTimeout(timer);
        node.port.onmessage = null;
        worker.terminate();
        URL.revokeObjectURL(url);
    }
}
