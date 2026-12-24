// Imported by display.mjs --benchmark. Record times inside the browser so
// CDP transport and PNG readback are outside the measured intervals.
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {writeFile} from "node:fs/promises";
import {setTimeout as delay} from "node:timers/promises";

function instrument() {
    const input = [], submits = [], frames = [], work = [];
    globalThis.measurements = {input, submits, frames, work};
    // Observe the device actually configured for the app's canvas. A separate
    // requestAdapter() probe could select another adapter or a fallback.
    const adapters = new WeakMap();
    const request = GPUAdapter.prototype.requestDevice;
    GPUAdapter.prototype.requestDevice = async function (...args) {
        const device = await request.apply(this, args);
        const info = device.adapterInfo ?? this.info;
        const {vendor, architecture, description} = info ?? {};
        const fallback = info?.isFallbackAdapter ?? this.isFallbackAdapter ?? null;
        adapters.set(device, {vendor, architecture, description, fallback});
        return device;
    };
    const configure = GPUCanvasContext.prototype.configure;
    GPUCanvasContext.prototype.configure = function (config) {
        const result = configure.call(this, config);
        if (this.canvas.id === "configurator") measurements.adapter = adapters.get(config.device);
        return result;
    };
    const frame = () => { frames.push(performance.now()); requestAnimationFrame(frame); };
    requestAnimationFrame(frame);
    for (const name of ["wheel", "pointerup"])
        addEventListener(name, () => input.push({name, at:performance.now()}), true);
    let acquired;
    const texture = GPUCanvasContext.prototype.getCurrentTexture;
    GPUCanvasContext.prototype.getCurrentTexture = function (...args) {
        const start = performance.now();
        const result = texture.apply(this, args);
        acquired = {start, ready:performance.now()};
        return result;
    };
    const submit = GPUQueue.prototype.submit;
    GPUQueue.prototype.submit = function (...args) {
        const begin = performance.now();
        const result = submit.apply(this, args);
        const end = performance.now();
        submits.push(end);
        if (acquired && measurements.profiling) {
            const item = {...acquired, begin, end};
            work.push(item);
            this.onSubmittedWorkDone().then(() => item.done = performance.now());
        }
        acquired = undefined;
        return result;
    };
}

function report(name, values) {
    const ordered = values.toSorted((a, b) => a - b);
    const quantile = p => ordered[Math.ceil(ordered.length * p) - 1]?.toFixed(2) ?? "–";
    console.log(name, "n", values.length, "p50", quantile(.50), "p95", quantile(.95), "ms");
}

// Probe the composited PNG, including an interior pixel on the A key.
async function read(data, y) {
    const bytes = Uint8Array.from(atob(data), c => c.charCodeAt(0));
    const image = await createImageBitmap(new Blob([bytes], {type:"image/png"}));
    const ctx = new OffscreenCanvas(image.width, image.height).getContext("2d");
    ctx.drawImage(image, 0, 0);
    const rgb = (x, y) => Array.from(ctx.getImageData(
        Math.round(x * devicePixelRatio), Math.round(y * devicePixelRatio), 1, 1
    ).data.slice(0, 3));
    return {nav:rgb(29,y), key:rgb(270,340), tab:rgb(133,84)};
}

export async function measure({call, evaluate, signal, host, errors, gpu, baseline, wasm}) {
    const scale = Number(process.env.DITTOKEYS_BENCH_SCALE ?? 1);
    assert.ok([1, 1.5].includes(scale));
    const sha256 = createHash("sha256").update(wasm).digest("hex");
    const browser = (await call("Browser.getVersion")).product;
    const results = {browser, scale, sha256, gpu, baseline};
    console.log(browser, gpu ? "Browser defaults" : "SwiftShader requested", scale + "x", sha256);
    const wait = ms => delay(ms, null, {signal});
    const mouse = (type, x, y, extra) => call("Input.dispatchMouseEvent", {type, x, y, ...extra});
    async function click(x, y) {
        await mouse("mouseMoved", x, y);
        for (const type of ["mousePressed","mouseReleased"])
            await mouse(type, x, y, {button:"left", clickCount:1});
    }
    const wheel = deltaY => mouse("mouseWheel", 283, 830, {deltaX:0, deltaY});
    async function capture(y, title) {
        assert.deepEqual(errors, []);
        const {data} = await call("Page.captureScreenshot");
        if (title) await writeFile("target/ui-browser-" + title + ".png", Buffer.from(data, "base64"));
        return evaluate(`(${read})("${data}", ${y})`);
    }
    async function timing(event, count) {
        const {input, submits} = await evaluate("measurements");
        const name = event === "Scroll" ? "wheel" : "pointerup";
        const events = input.filter(e => e.name === name).slice(-count).map(e => e.at);
        assert.equal(events.length, count, event);
        const ms = events.map(t => submits.find(v => v >= t) - t);
        assert.ok(ms.every(Number.isFinite), "No WebGPU submission after " + event);
        return ms;
    }
    await call("Page.addScriptToEvaluateOnNewDocument", {source:`(${instrument})()`});
    await call("Emulation.setDeviceMetricsOverride", {width:1280, height:900, deviceScaleFactor:scale, mobile:false});
    for (const preference of ["no-preference", "reduce"]) {
        await call("Emulation.setEmulatedMedia", {features:[{name:"prefers-reduced-motion",value:preference}]});
        await call("Page.navigate", {url:"http://" + host + "/?scale=" + scale});
        await wait(1800);
        const reduced = preference === "reduce";
        assert.equal(await evaluate("matchMedia('(prefers-reduced-motion: reduce)').matches"), reduced);
        let ready = false;
        for (let i = 0; i < 50 && !ready; i++) {
            await wait(100);
            if (await evaluate("!!window.measurements?.submits.length && !document.querySelector('output')"))
                ready = (await capture(61)).tab[0] > 170;
        }
        assert.ok(ready, "Missing Base page");
        const adapter = await evaluate("measurements.adapter");
        console.log(preference, adapter);
        assert.ok(adapter, "No WebGPU device observed on configurator canvas");
        if (gpu) {
            assert.equal(adapter.fallback, false, "Cannot verify a non-fallback WebGPU adapter");
            assert.doesNotMatch(JSON.stringify(adapter), /swiftshader|llvmpipe|software|basic render/i);
        }
        const samples = results[preference] = {adapter, switches:[], scroll:[]};
        // Warm each route first, then verify every selected navigation indicator.
        for (let round = 0; round < 4; round++) {
            for (const [label,y] of [["Behaviours",121], ["Typing",181], ["Game mode",301], ["Keymap",61]]) {
                await click(48,y);
                await wait(370);
                const {nav} = await capture(y);
                assert.ok(nav[2] > 60, label + " missing selection " + nav);
                if (round) samples.switches.push(...await timing(label, 1));
            }
        }
        report("Release to next WebGPU submit", samples.switches);
        // The Keymap page is the last one open, and the one that scrolls.
        await mouse("mouseMoved",283,830);
        for (let n = 0; n < 10; n++) {
            await wheel(10 * scale);
            await wait(80);
        }
        await wait(480);
        samples.scroll.push(...await timing("Scroll",10));
        const scrolled = await capture(61,"scroll");
        assert.ok(scrolled.tab[0] < 100, "Keymap did not scroll");
        await wheel(-150 * scale);
        await wait(400);
        await click(44,241); // Lighting
        await wait(550);
        await click(653,610); // Horizontal rainbow
        await wait(350);
        await click(350,742); // Effect colour
        await wait(400);
        await click(276,882); // LED brightness
        await wait(350);
        await mouse("mouseMoved",283,830);
        await wait(650);
        report("Wheel to next WebGPU submit", samples.scroll);
        for (const moving of [!reduced, reduced]) {
            const name = moving ? "live" : "paused";
            const before = await capture(241,name);
            const start = await evaluate("performance.now()");
            await wait(2200);
            const {submits, frames} = await evaluate(`({
                submits:measurements.submits.filter(t => t >= ${start}),
                frames:measurements.frames.filter(t => t >= ${start}),
            })`);
            const after = await capture(241);
            console.log(name, "A pixel", before.key, "→", after.key, "submits", submits.length);
            assert.ok(Math.max(...before.key) > 60, "A key is dark");
            assert.equal(before.key.join() !== after.key.join(), moving, name + " A key motion");
            const intervals = submits.slice(1).map((t,i) => t - submits[i]);
            const rate = intervals.length
                ? 1000 * intervals.length / (submits.at(-1) - submits[0])
                : submits.length === 0 ? 0 : null;
            console.log(name, "submissions per second", rate?.toFixed(2) ?? "–");
            if (gpu && !baseline) {
                // Allow timer jitter at the boundaries of the sampling window.
                if (moving) assert.ok(rate !== null && rate < 62, "Preview exceeds 60 fps");
                else assert.equal(submits.length, 0, "Paused preview kept drawing");
            }
            report(name + " submit interval", intervals);
            const cadence = frames.slice(1).map((t,i) => t - frames[i]);
            report(name + " RAF interval", cadence);
            samples[name] = {submits:submits.length, rate, intervals, cadence,
                before:before.key, after:after.key};
            if (moving) {
                assert.ok(submits.length > 1, "No live submissions");
                // Run the fence probe separately; registering callbacks can itself
                // affect submission cadence, and includes time spent in the queue.
                await evaluate("measurements.profiling = true");
                await wait(3000);
                await evaluate("measurements.profiling = false");
                await wait(600);
                const work = await evaluate("measurements.work");
                assert.ok(work.length, "No submitted canvas textures");
                samples.queue = work;
                report("Canvas acquisition", work.map(t => t.ready - t.start));
                report("Acquire through submit", work.map(t => t.end - t.start));
                report("Submit through completion callback", work.filter(t => t.done).map(t => t.done - t.end));
            }
            if (moving || reduced) {
                await click(1180,69); // Play or pause
                await wait(550);
            }
        }
    }
    const prefix = "target/web-performance-" + (baseline ? "baseline-" : "") + (gpu ? "gpu-" : "");
    await writeFile(prefix + scale * 100 + ".json", JSON.stringify(results));
}
