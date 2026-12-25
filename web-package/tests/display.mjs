// Run from the repository root with Node 22+ after building target/web.
// Uses a temporary headless Edge profile. No device or network permissions.
import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {once} from "node:events";
import {mkdtemp, readFile, rm, writeFile} from "node:fs/promises";
import {createServer} from "node:http";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {setTimeout as delay} from "node:timers/promises";

const exe = process.env.DITTOKEYS_CHROMIUM ?? "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe";
const benchmark = process.argv.includes("--benchmark");
const gpu = benchmark && process.env.DITTOKEYS_BENCH_GPU === "1";
const baseline = benchmark && process.env.DITTOKEYS_BENCH_BASELINE === "1";
const packageDir = baseline ? "target/web-benchmark-baseline" : "target/web";
const assets = new Map();
for (const [file, type] of [
    ["index.html", "text/html; charset=utf-8"],
    ["configurator.js", "text/javascript"],
    ["configurator_bg.wasm", "application/wasm"],
    ["Inter-LICENSE.txt", "text/plain; charset=utf-8"],
    ["RobotoFlex-LICENSE.txt", "text/plain; charset=utf-8"],
    ["JetBrainsMono-LICENSE.txt", "text/plain; charset=utf-8"],
    ["SourceCodePro-LICENSE.txt", "text/plain; charset=utf-8"],
]) assets.set("/" + file, [type, await readFile(join(packageDir, file))]);

const server = createServer((req, res) => {
    const asset = assets.get(["/?scale=1", "/?scale=1.5"].includes(req.url) ? "/index.html" : req.url);
    if (!asset || req.method !== "GET" || req.headers.host !== host) return res.writeHead(404).end();
    res.writeHead(200, {
        "Content-Type": asset[0],
        "Content-Security-Policy": "default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'",
        "Permissions-Policy": "hid=(), serial=(), usb=()",
        "Cross-Origin-Opener-Policy": "same-origin",
        "Cross-Origin-Embedder-Policy": "require-corp",
    }).end(asset[1]);
});
const profile = await mkdtemp(join(tmpdir(), "dittokeys-display-"));
let browser, ws, host;
const stopped = new AbortController();
const cancel = () => stopped.abort();
process.once("SIGINT", cancel);
process.once("SIGTERM", cancel);
const signal = AbortSignal.any([stopped.signal, AbortSignal.timeout(benchmark ? 240000 : 90000)]);
try {
    server.listen(0, "127.0.0.1");
    await once(server, "listening", {signal});
    host = "127.0.0.1:" + server.address().port;
    // Check loopback access before launching Edge, including in restricted CI.
    for (const font of ["Inter", "JetBrainsMono", "RobotoFlex", "SourceCodePro"]) {
        const license = await fetch(`http://${host}/${font}-LICENSE.txt`, {signal});
        assert.equal(await license.text(), await readFile(`configurator/fonts/${font}-LICENSE`, "utf8"));
    }
    browser = spawn(exe, [
        "--headless=new", "--no-first-run", "--no-default-browser-check",
        "--user-data-dir=" + profile, "--remote-debugging-port=0",
        "--disable-background-networking", "--disable-component-update", "--disable-sync",
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
        ...(gpu ? [] : ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--enable-unsafe-webgpu"]),
        "about:blank",
    ], {windowsHide:true, stdio:"ignore"});
    await once(browser, "spawn", {signal});
    browser.once("exit", code => { if (code) cancel(); });
    const until = Date.now() + 12000;
    let port, endpoint, sessionId;
    while (!port || !endpoint) {
        if (Date.now() > until) throw Error("No DevToolsActivePort, browser exit " + browser.exitCode);
        await delay(50, null, {signal});
        try { [port,endpoint] = (await readFile(join(profile, "DevToolsActivePort"), "utf8")).trim().split(/\r?\n/); }
        catch (e) { if (e.code !== "ENOENT") throw e; }
    }
    assert.match(port, /^\d+$/);
    assert.match(endpoint, /^\/devtools\/browser\/[a-zA-Z0-9-]+$/);
    ws = new WebSocket("ws://127.0.0.1:" + port + endpoint);
    await once(ws, "open", {signal});
    const pending = new Map(), errors = [];
    let id = 0;
    ws.addEventListener("message", ev => {
        const {id, result, error, method, params} = JSON.parse(ev.data);
        if (method === "Runtime.exceptionThrown") {
            const info = params.exceptionDetails;
            errors.push(info.exception?.description ?? info.text);
        }
        if (method === "Runtime.consoleAPICalled" && params.type === "error")
            errors.push(params.args.map(a => a.value ?? a.description).join(" "));
        if (!pending.has(id)) return;
        const {resolve, reject} = pending.get(id);
        pending.delete(id);
        if (error) reject(Error(error.message)); else resolve(result);
    });
    function call(method, params = {}) {
        signal.throwIfAborted();
        return new Promise((resolve, reject) => {
            pending.set(++id, {resolve, reject});
            ws.send(JSON.stringify({id, method, params, sessionId}));
        });
    }
    signal.addEventListener("abort", () => {
        for (const waiter of pending.values()) waiter.reject(signal.reason);
    });
    async function evaluate(expression) {
        const r = await call("Runtime.evaluate", {expression, awaitPromise:true, returnByValue:true});
        if (r.exceptionDetails) throw Error(r.exceptionDetails.exception?.description);
        return r.result.value;
    }
    const {targetId} = await call("Target.createTarget",{url:"about:blank"});
    ({sessionId} = await call("Target.attachToTarget",{targetId,flatten:true}));
    await call("Runtime.enable");
    await call("Page.enable");
    // Read pixels from the composited PNG, never from the app's graphics context.
    async function sample(data) {
        const bytes = Uint8Array.from(atob(data), c => c.charCodeAt(0));
        const image = await createImageBitmap(new Blob([bytes], {type:"image/png"}));
        const ctx = new OffscreenCanvas(image.width, image.height).getContext("2d");
        ctx.drawImage(image, 0, 0);
        const {width, height} = image;
        const pixels = ctx.getImageData(0, 0, width, height).data;
        const scale = devicePixelRatio;
        const red = (x, y) => pixels[4 * (Math.round(y * scale) * width + Math.round(x * scale))];
        const narrow = width === 660 * scale;
        const ink = (x, y, w, h) => {
            let count = 0;
            for (let j = 0; j < h * scale; j++)
                for (let i = 0; i < w * scale; i++)
                    if (red(x + i / scale, y + j / scale) > 125) count++;
            return count;
        };
        const keys = narrow ? [[86,302], [142,270], [332,270]] : [[232,311], [332,251], [692,251]];
        // The extra ink at each arrowhead moves its centre of mass toward
        // the tip. Four identical missing glyphs cannot pass this check.
        const tilt = (x, y, vertical) => {
            const coords = [];
            for (let j = 0; j < 17 * scale; j++)
                for (let i = 0; i < 22 * scale; i++)
                    if (red(x + i / scale, y + j / scale) > 118) coords.push(vertical ? j : i);
            return coords.reduce((a,b) => a+b, 0) / coords.length -
                (Math.min(...coords) + Math.max(...coords)) / 2;
        };
        return {
            width, height,
            base:narrow ? red(181,168) : red(133,84),
            alt:narrow ? red(237,168) : red(189,84),
            arrows:narrow
                ? [tilt(532,365,false), tilt(594,365,false), tilt(564,333,true), tilt(564,365,true)]
                : [tilt(1055,432,false), tilt(1175,432,false), tilt(1113,372,true), tilt(1113,432,true)],
            nav:narrow && [120,204,288,372,456,540].every(x =>
                ink(x - 11,82,22,20) > 4 && ink(x - 34,111,68,13) > 8),
            typing:narrow && red(266,92) > 40 && red(98,92) < 40,
            selectedA:narrow && ink(81,305,6,12) > 5,
            // On AltGr, A/E/O become å/ä/ö. Compare the bright glyph masks,
            // excluding the Shift sublabels and bottom accent bars.
            letters:keys.map(([x,y]) => {
                let ink = "";
                for (let j = 1; j < 17 * scale; j++)
                    for (let i = 3; i < 21 * scale; i++)
                        if (red(x + i / scale, y + j / scale) > 140) ink += i + "," + j + ";";
                return ink;
            }),
        };
    }
    async function click(x, y) {
        for (const type of ["mousePressed","mouseReleased"])
            await call("Input.dispatchMouseEvent", {type, x, y, button:"left", clickCount:1});
    }
    async function display(scale, width, height) {
        const narrow = width === 660;
        await call("Emulation.setDeviceMetricsOverride", {width, height, deviceScaleFactor:scale, mobile:false});
        await call("Page.navigate", {url:"http://" + host + "/?scale=" + scale});
        async function capture(name, ready) {
            for (let attempt = 0; attempt < 50; attempt++) {
                await delay(120, null, {signal});
                assert.deepEqual(errors, []);
                if (!await evaluate(`location.search === "?scale=${scale}" && !document.querySelector("output")
                     && document.querySelector("canvas")?.width === ${width * scale}
                     && document.querySelector("canvas")?.height === ${height * scale}`)) continue;
                const {data} = await call("Page.captureScreenshot");
                const p = await evaluate(`(${sample})("${data}")`);
                assert.equal(p.width, width * scale);
                assert.equal(p.height, height * scale);
                if (ready(p)) {
                    if (narrow) assert.ok(p.nav, "Missing navigation icon or label");
                    const path = "target/web-display-" + (narrow ? "narrow-" : "") + name + scale * 100 + ".png";
                    await writeFile(path, Buffer.from(data, "base64"));
                    console.log(path, p.width, "×", p.height);
                    return p;
                }
            }
            throw Error("Missing " + (name || "Base") + " at " + width + " × " + scale);
        }
        const {arrows:[left,right,up,down]} = await capture("", p => p.base > 165 && p.alt < 80);
        assert.ok(left < 0 && right > 0 && up < 0 && down > 0, "Invalid arrow legends");
        if (narrow) await click(106,316); // A key
        await click(narrow ? 230 : 182, narrow ? 153 : 69);
        const {letters, selectedA} = await capture("altgr-", p => p.base < 80 && p.alt > 165);
        assert.ok(letters.every(Boolean) && new Set(letters).size === 3, "Missing AltGr legends");
        if (narrow) {
            assert.ok(selectedA, "A selection missing after switching layers");
            await click(288,92);
            await capture("typing-", p => p.typing);
        }
    }
    if (benchmark) {
        const {measure} = await import("./performance.mjs");
        const wasm = assets.get("/configurator_bg.wasm")[1];
        await measure({call, evaluate, signal, host, errors, gpu, baseline, wasm});
    } else {
        for (const scale of [1, 1.5]) {
            await display(scale, 1280, 900);
            await display(scale, 660, 840);
        }
    }
    assert.deepEqual(errors, []);
} finally {
    server.close();
    server.closeAllConnections();
    if (ws?.readyState === WebSocket.OPEN) {
        ws.send(JSON.stringify({id:99000,method:"Browser.close"}));
        await Promise.race([once(ws, "close"), delay(10000, null, {ref:false})]);
        ws.close();
    }
    if (browser?.pid && browser.exitCode === null) {
        const exited = once(browser, "exit");
        const guard = setTimeout(() => browser.kill(), 10000);
        await exited;
        clearTimeout(guard);
    }
    // On Windows the launcher can exit before the browser and GPU process
    // have released the profile's lockfile.
    await rm(profile, {recursive:true, force:true, maxRetries:10, retryDelay:200});
}
