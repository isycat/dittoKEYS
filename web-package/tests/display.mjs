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
const assets = new Map();
for (const [file, type] of [
    ["index.html", "text/html; charset=utf-8"],
    ["configurator.js", "text/javascript"],
    ["configurator_bg.wasm", "application/wasm"],
    ["Inter-LICENSE.txt", "text/plain; charset=utf-8"],
]) assets.set("/" + file, [type, await readFile(join("target/web", file))]);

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
const signal = AbortSignal.any([stopped.signal, AbortSignal.timeout(90000)]);
try {
    server.listen(0, "127.0.0.1");
    await once(server, "listening", {signal});
    host = "127.0.0.1:" + server.address().port;
    // Check loopback access before launching Edge, including in restricted CI.
    const license = await fetch("http://" + host + "/Inter-LICENSE.txt", {signal});
    assert.equal(await license.text(), await readFile("configurator/fonts/Inter-LICENSE", "utf8"));
    browser = spawn(exe, [
        "--headless=new", "--no-first-run", "--no-default-browser-check",
        "--user-data-dir=" + profile, "--remote-debugging-port=0",
        "--disable-background-networking", "--disable-component-update", "--disable-sync",
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
        "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--enable-unsafe-webgpu",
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
            width, height, base:red(134, 110), alt:red(204, 110),
            arrows:[tilt(1036,479,false), tilt(1150,479,false), tilt(1093,422,true), tilt(1093,479,true)],
            // On AltGr, A/E/O become å/ä/ö. Compare the bright glyph masks,
            // excluding the Shift sublabels and bottom accent bars.
            letters:[[253,365], [353,308], [695,308]].map(([x,y]) => {
                let ink = "";
                for (let j = 1; j < 17 * scale; j++)
                    for (let i = 3; i < 21 * scale; i++)
                        if (red(x + i / scale, y + j / scale) > 140) ink += i + "," + j + ";";
                return ink;
            }),
        };
    }
    for (const scale of [1, 1.5]) {
        await call("Emulation.setDeviceMetricsOverride", {width:1280, height:900, deviceScaleFactor:scale, mobile:false});
        await call("Page.navigate", {url:"http://" + host + "/?scale=" + scale});
        async function capture(alt) {
            for (let attempt = 0; attempt < 50; attempt++) {
                await delay(120, null, {signal});
                assert.deepEqual(errors, []);
                if (!await evaluate(`location.search === "?scale=${scale}" && !document.querySelector("output")
                     && document.querySelector("canvas")?.width === ${1280 * scale}
                     && document.querySelector("canvas")?.height === ${900 * scale}`)) continue;
                const {data} = await call("Page.captureScreenshot");
                const p = await evaluate(`(${sample})("${data}")`);
                assert.equal(p.width, 1280 * scale);
                assert.equal(p.height, 900 * scale);
                if (alt ? p.base < 80 && p.alt > 165 : p.base > 165 && p.alt < 80) {
                    const path = "target/web-display-" + (alt ? "altgr-" : "") + scale * 100 + ".png";
                    await writeFile(path, Buffer.from(data, "base64"));
                    console.log(path, p.width, "×", p.height);
                    return p;
                }
            }
            throw Error("Missing " + (alt ? "AltGr" : "Base") + " at scale " + scale);
        }
        const {arrows:[left,right,up,down]} = await capture(false);
        assert.ok(left < 0 && right > 0 && up < 0 && down > 0, "Invalid arrow legends");
        for (const type of ["mousePressed","mouseReleased"])
            await call("Input.dispatchMouseEvent", {type, x:230, y:110, button:"left", clickCount:1});
        const {letters} = await capture(true);
        assert.ok(letters.every(Boolean) && new Set(letters).size === 3, "Missing AltGr legends");
    }
    assert.deepEqual(errors, []);
} finally {
    server.close();
    server.closeAllConnections();
    if (ws?.readyState === WebSocket.OPEN) {
        ws.send(JSON.stringify({id:99000,method:"Browser.close"}));
        await Promise.race([once(ws, "close"),delay(1500)]);
        ws.close();
    }
    if (browser?.pid && browser.exitCode === null) {
        const exited = once(browser, "exit");
        const guard = setTimeout(() => browser.kill(), 3000);
        await exited;
        clearTimeout(guard);
    }
    await rm(profile, {recursive:true, force:true, maxRetries:3, retryDelay:100});
}
