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
const behaviour = process.argv.includes("--behaviour");
const gpu = benchmark && process.env.DITTOKEYS_BENCH_GPU === "1";
const baseline = benchmark && process.env.DITTOKEYS_BENCH_BASELINE === "1";
const packageDir = baseline ? "target/web-benchmark-baseline" : "target/web";
const assets = new Map();
for (const [file, type] of [
    ["index.html", "text/html; charset=utf-8"],
    ["dittoKEYS.png", "image/png"],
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
// The display run captures 40 full frames across two scales and widths.
// Bound the whole run independently of the per-screen checks and frame timings.
const signal = AbortSignal.any([stopped.signal, AbortSignal.timeout(240000)]);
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
    async function readPixels(data, sample, arg) {
        const bytes = Uint8Array.from(atob(data), c => c.charCodeAt(0));
        const image = await createImageBitmap(new Blob([bytes], {type:"image/png"}));
        const ctx = new OffscreenCanvas(image.width, image.height).getContext("2d");
        ctx.drawImage(image, 0, 0);
        const {width, height} = image;
        const pixels = ctx.getImageData(0, 0, width, height).data;
        const scale = devicePixelRatio;
        const pixel = (x, y, channel) =>
            pixels[4 * (Math.round(y * scale) * width + Math.round(x * scale)) + channel];
        const red = (x, y) => pixel(x, y, 0);
        const green = (x, y) => pixel(x, y, 1);
        const ink = (x, y, w, h) => {
            let count = 0;
            for (let j = 0; j < h * scale; j++)
                for (let i = 0; i < w * scale; i++)
                    if (red(x + i / scale, y + j / scale) > 125) count++;
            return count;
        };
        return sample({width, height, scale, red, green, ink}, arg);
    }
    async function screenshot(sample, arg = null) {
        const {data} = await call("Page.captureScreenshot");
        const values = await evaluate(`(${readPixels})("${data}", ${sample}, ${JSON.stringify(arg)})`);
        return {data, values};
    }
    function sample({width, height, scale, red, ink}, tabX) {
        const narrow = width === 660 * scale;
        const keys = narrow ? [[161,291], [211,262], [382,262]] : [[234,358], [339,298], [699,298]];
        const tabY = narrow ? 140 : 100;
        const underline = x => red(tabX + x, tabY + 32);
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
            // Esc starts on the last row of the narrow picker. Check both
            // horizontal edges of its outline and ink on all five rows.
            rows: narrow && [664,698,732,766,800].every(y => ink(118,y-8,20,16) > 4),
            esc: narrow && [650,786].map(y => [0,27].every(dy =>
                ink(122,y+dy-1,24,3) >= 20 * scale)),
            base:underline(25),
            alt:underline(85),
            bare:red(tabX + 25, tabY + 4) === red(tabX + 25, tabY - 3),
            badge:red(tabX + 101, tabY + 17),
            badgeLine:underline(103),
            pause:underline(199),
            // Sample above the letters, across both ends of Navigation remaps
            // and into the next tab. A centred, shrunken highlight must fail.
            remaps:[6,68,129,150].map(x => red(tabX + x, tabY + 5)),
            arrows:narrow
                ? [tilt(550,348,false), tilt(606,348,false), tilt(578,318,true), tilt(578,348,true)]
                : [tilt(1061,479,false), tilt(1181,479,false), tilt(1121,419,true), tilt(1121,479,true)],
            nav:[116,180,244,308,372,436].every(y =>
                ink(33,y-10,22,20) > 4 && ink(10,y+21,68,14) > 8),
            typing:red(24,244) > 55 && red(24,116) < 40,
            selectedA:narrow && ink(156,292,5,16) > 5,
            lighting:red(24,308) > 55,
            edge:red(narrow ? 153 : 222, tabY + 49),
            neighbour:red(narrow ? 196 : 313, tabY + 49),
            // A bright emitter is round and scales with the switch pitch.
            // Sample outside its disc, but still inside its wide hit area.
            outsideLight:red(narrow ? 158 : 230, tabY + 49),
            swatch:red(narrow ? 166 : 183, narrow ? 412 : 573),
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
        // The hit area starts 10 dp before the keyboard's left edge.
        const start = narrow ? 88 : 105;
        await call("Emulation.setDeviceMetricsOverride", {width, height, deviceScaleFactor:scale, mobile:false});
        await call("Page.navigate", {url:"http://" + host + "/?scale=" + scale});
        async function capture(name, ready) {
            for (let attempt = 0; attempt < 50; attempt++) {
                await delay(120, null, {signal});
                assert.deepEqual(errors, []);
                if (!await evaluate(`location.search === "?scale=${scale}" && !document.querySelector("output")
                     && document.querySelector("canvas")?.width === ${width * scale}
                     && document.querySelector("canvas")?.height === ${height * scale}`)) continue;
                const {data, values:p} = await screenshot(sample, start);
                assert.equal(p.width, width * scale);
                assert.equal(p.height, height * scale);
                if (ready(p)) {
                    assert.ok(p.nav, "Missing navigation icon or label");
                    const path = "target/web-display-" + (narrow ? "narrow-" : "") + name + scale * 100 + ".png";
                    await writeFile(path, Buffer.from(data, "base64"));
                    console.log(path, p.width, "×", p.height);
                    return p;
                }
            }
            throw Error("Missing " + (name || "Base") + " at " + width + " × " + scale);
        }
        const {arrows:[left,right,up,down], bare, badge} = await capture("", p => p.base > 165 && p.alt < 80);
        assert.ok(bare, "Layer tabs must sit directly on the page");
        assert.ok(Math.abs(badge - 55) <= 3, "Missing neutral AltGr count badge");
        assert.ok(left < 0 && right > 0 && up < 0 && down > 0, "Invalid arrow legends");
        const y = narrow ? 157 : 117;
        if (narrow) {
            await capture("first-", p => p.rows && p.esc[1]);
            await click(618,798);
            await capture("next-", p => p.rows && p.esc[0] && !p.esc[1]);
            await click(618,666);
            await capture("previous-", p => p.rows && !p.esc[0] && p.esc[1]);
            await click(165,308); // A key
        }
        await click(start + 107, y); // The badge belongs to the AltGr tab.
        const {letters, selectedA, badgeLine} = await capture("altgr-", p => p.base < 80 && p.alt > 165);
        assert.ok(badgeLine > 165, "AltGr underline stops before its badge");
        assert.ok(letters.every(Boolean) && new Set(letters).size === 3, "Missing AltGr legends");
        if (narrow) {
            assert.ok(selectedA, "A selection missing after switching layers");
            await click(44,244);
            await capture("typing-", p => p.typing);
        }
        await click(44,180); // Behaviours
        await capture("remaps-", p => p.base > 165 && p.alt > 165);
        await click(start + 199, y);
        await capture("pause-", p => p.pause > 165 && p.base < 80);
        await call("Input.dispatchMouseEvent", {type:"mouseMoved", x:start + 68, y});
        const {remaps:[leftEdge, middle, rightEdge, next]} =
            await capture("hover-", p => p.pause > 165 && p.remaps[1] > p.remaps[3] + 8);
        assert.ok(leftEdge > next + 8 && rightEdge > next + 8 &&
            Math.abs(leftEdge - middle) < 3 && Math.abs(rightEdge - middle) < 3,
            "Hover must cover the whole Navigation remaps label");
        await click(44,308);
        await capture("lighting-", p => p.lighting && p.base > 165);
        await click(start + 105,y);
        await capture("paint-", p => p.swatch > 220 && p.edge < 80);
        await click(narrow ? 166 : 183,narrow ? 412 : 573);
        await click(narrow ? 153 : 222,y + 32);
        const {outsideLight} = await capture("edge-", p => p.edge > 220 && p.neighbour < 80);
        assert.ok(outsideLight < 125, "Edge light fills its pointer target");
    }
    if (behaviour) {
        const {check} = await import("./behaviour.mjs");
        await check({call, evaluate, signal, host, errors, screenshot});
    } else if (benchmark) {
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
