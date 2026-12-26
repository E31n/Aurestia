// Browser-owned resources stay on the page. The worker only needs the two transferable endpoints and the rate.
export async function openGraph(script, wait) {
    const context = new AudioContext({latencyHint: "interactive"});
    // A site that forbids scripts from blob addresses names its own copy of the worklet.
    const own = globalThis.Aurestia?.worklet;
    const url = own || URL.createObjectURL(new Blob([script], {type: "text/javascript"}));
    try {
        await context.audioWorklet.addModule(url);
        const node = new AudioWorkletNode(context, "aurestia", {numberOfInputs: 0, outputChannelCount: [2]});
        node.connect(context.destination);
        const feed = new MessageChannel();
        const page = new MessageChannel();
        node.port.postMessage({feed: feed.port1}, [feed.port1]);
        const graph = {
            context, node, feed: feed.port2, page: page.port2, control: page.port1,
            ready: false, closed: false, gain: 1, samples: new Float32Array(0),
        };
        bind(graph);
        if (!wait && (context.state === "running" || navigator.userActivation?.hasBeenActive)) {
            graph.activate();
        }
        return graph;
    } catch (error) {
        await context.close();
        throw error;
    } finally {
        if (!own) URL.revokeObjectURL(url);
    }
}

const gestures = ["pointerdown", "pointerup", "keydown", "click"];

function unlisten(graph) {
    for (const event of gestures) window.removeEventListener(event, graph.activate, true);
}

export async function resumeGraph(graph) {
    // Call resume synchronously in the input handler. Only a running context may release a pending play.
    await graph.context.resume();
    if (!graph.closed && !graph.ready && graph.context.state === "running") {
        graph.ready = true;
        unlisten(graph);
        graph.control.postMessage(["ready"]);
    }
}

function bind(graph) {
    const {context, control} = graph;
    graph.activate = () => resumeGraph(graph).catch(() => {}); // a later gesture can retry
    for (const event of gestures) window.addEventListener(event, graph.activate, true);

    let revision = 0;
    graph.refresh = async () => {
        const current = ++revision;
        let devices = [];
        if (typeof context.setSinkId === "function" && navigator.mediaDevices) {
            try {
                const all = await navigator.mediaDevices.enumerateDevices();
                devices = all.filter(d => d.kind === "audiooutput" && d.deviceId && d.deviceId !== "default")
                    .map(d => [d.deviceId, d.label]);
            } catch {
                // Permission or feature policy may leave only the default.
            }
        }
        if (!graph.closed && revision === current) control.postMessage(["devices", devices]);
    };
    navigator.mediaDevices?.addEventListener("devicechange", graph.refresh);
    graph.refresh();
    let routing = Promise.resolve();
    control.onmessage = ({data: [kind, value, id]}) => {
        switch (kind) {
            case "select":
                // Serialize asynchronous route changes. Never start the new producer on the old route.
                routing = routing.then(async () => {
                    try {
                        if (typeof context.setSinkId === "function") {
                            if (context.sinkId !== id) await context.setSinkId(id);
                        } else if (id) {
                            throw new Error("output selection unavailable");
                        }
                        control.postMessage(["selected", value, true]);
                    } catch {
                        control.postMessage(["selected", value, false]);
                    }
                });
                break;
            case "gain":
                graph.gain = value;
                break;
            case "tap":
                graph.samples = value;
                control.postMessage(["read"]);
                break;
            case "clear":
                graph.samples = new Float32Array(0);
                break;
        }
    };
}

export function graphNode(graph) { return graph.node; }
export function feedPort(graph) { return graph.feed; }
export function pagePort(graph) { return graph.page; }
export function isWaiting(graph) { return !graph.ready; }

export function setGain(graph, gain) {
    graph.gain = gain;
    graph.node.port.postMessage({gain});
}

export function readTap(graph, length) {
    const samples = graph.samples;
    const tail = samples.slice(Math.max(0, samples.length - length));
    for (let i = 0; i < tail.length; ++i) tail[i] *= graph.gain;
    return tail;
}

export function closeGraph(graph) {
    graph.closed = true;
    unlisten(graph);
    navigator.mediaDevices?.removeEventListener("devicechange", graph.refresh);
    graph.control.close();
    graph.node.disconnect();
    graph.node.port.close();
    graph.context.close().catch(() => {});
}
