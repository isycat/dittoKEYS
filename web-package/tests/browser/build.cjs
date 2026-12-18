// Separate WASM instances model tabs sharing Web Locks and persistent storage.
// The Rust guest handles the actual request and reply protocol in memory.
const assert = require("node:assert/strict");
const { setImmediate: tick } = require("node:timers/promises");
const modulePath = require.resolve(process.argv[2]);
const first = require(modulePath);
delete require.cache[modulePath];
const second = require(modulePath);
assert.notEqual(first, second);

let held = false, mounts = 0, mode = "normal", response, onRun;
const ids = new Set();
const generated = new Set();
globalThis.crossOriginIsolated = true;
Object.defineProperty(globalThis, "crypto", { value: {
    getRandomValues(bytes) {
        assert(bytes instanceof Uint8Array);
        assert.equal(bytes.length, 16);
        bytes.fill(generated.size + 1);
        generated.add(Buffer.from(bytes).toString("hex"));
        return bytes;
    },
} });
Object.defineProperty(globalThis, "navigator", { value: { locks: {
    async request(name, options, callback) {
        assert.equal(name, "dittokeys-test-id");
        assert.deepEqual(options, { ifAvailable: true });
        if (mode === "denied") throw Error("lock policy denied");
        if (held) return callback(null);
        held = true;
        try { return await callback({ name }); }
        finally { held = false; }
    },
} } });

const output = {
    readFileAsBlob(path) {
        assert(held);
        assert.equal(path, "/response");
        return response;
    },
};
globalThis.loadCheerpX = async () => {
    assert(held);
    if (mode === "startup") throw Error("runtime unavailable");
    const disk = {}, upper = {}, root = {};
    let request;
    const input = {
        writeFile(path, bytes) {
            assert(held);
            assert.equal(path, "/request");
            request = Buffer.from(bytes);
            assert.equal(request.toString("ascii", 16, 20), "DKB1");
            const id = request.toString("hex", 0, 16);
            assert(generated.has(id) && !ids.has(id), "expected a fresh build ID");
            ids.add(id);
        },
    };
    const linux = {
        async run(exe, args, options) {
            assert(held);
            assert.equal(exe, "/usr/bin/ditto-build");
            assert.deepEqual(args, ["--browser"]);
            assert.deepEqual(options, { uid: 1000, gid: 1000, cwd: "/work" });
            if (onRun) await onRun();
            if (mode === "stopped") return { status: 1 };
            if (mode === "failure") throw Error("guest failed");
            if (mode === "normal") response = new Blob([first.guest_reply(request)]);
            else assert.equal(mode, "stale");
            return { status: 0 };
        },
    };
    return {
        HttpBytesDevice: { create(url) { assert.equal(url, "./test-id.ext2"); return disk; } },
        IDBDevice: { create(name) {
            if (name === "ditto-test-id") return upper;
            assert.equal(name, "ditto-out-test-id");
            return output;
        } },
        OverlayDevice: { create(base, overlay) {
            assert.equal(base, disk);
            assert.equal(overlay, upper);
            return root;
        } },
        DataDevice: { create: () => input },
        Linux: { create({ mounts: devices }) {
            assert.equal(devices.find(d => d.path === "/").dev, root);
            assert.equal(devices.find(d => d.path === "/input").dev, input);
            assert.equal(devices.find(d => d.path === "/output").dev, output);
            mounts++;
            return linux;
        } },
    };
};

async function failure(tab, scenario, message) {
    mode = scenario;
    await assert.rejects(tab.browser_compile("// test", false), message);
    await tick();
    assert(!held, "lock leaked after " + scenario);
    mode = "normal";
}

async function test() {
    await failure(first, "denied", /lock policy denied/);
    await failure(first, "startup", /runtime unavailable/);
    // Keep the first VM inside run() while its tab and a different tab
    // independently attempt to start a second VM on the same disk.
    let started, resume;
    const running = new Promise(resolve => { started = resolve; });
    const paused = new Promise(resolve => { resume = resolve; });
    onRun = () => { started(); return paused; };
    const build = first.browser_compile("// å", false);
    await running;
    onRun = null;
    for (const tab of [first, second])
        await assert.rejects(tab.browser_compile("// concurrent", false), /disk is in use/);
    resume();
    const binary = await build;
    assert.equal(binary.length, 8192);
    assert.equal(binary.at(-1), 0);
    assert(held, "warm session must retain the disk");
    await assert.rejects(second.browser_compile("// another tab", false), /disk is in use/);
    await assert.rejects(first.browser_compile("broken", true), /error\[E0425\]: missing symbol/);
    assert(held);
    assert.equal((await first.browser_compile("// fixed", true)).at(-1), 1);
    assert.equal(mounts, 1, "compiler diagnostics should preserve the warm VM");

    // A successful process exit does not prove that the persistent file is new.
    await failure(first, "stale", /does not match this request/);
    await failure(second, "stopped", /stopped before returning/);
    assert.equal(mounts, 2);
    await failure(first, "failure", /guest failed/);
    assert.deepEqual(await second.browser_compile("// recovered", false), binary);
    assert.equal(mounts, 4);
    console.log("Browser build locks, warm reuse, stale response and failure recovery passed");
}

// A pending Promise alone would allow Node to exit with success on deadlock.
const timeout = setTimeout(() => assert.fail("browser build deadlocked"), 10000);
test().finally(() => clearTimeout(timeout));
