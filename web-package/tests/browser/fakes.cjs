'use strict';
const assert = require('node:assert/strict');
const fixture = require(process.argv[2]);
const usb = {usbVendorId: 0x03eb, usbProductId: 0x6124};
const raw = {vendorId: 0x04d8, productId: 0xeed2, usagePage: 0xff60, usage: 0x61};
const stalled = () => new Promise(() => {});
let mode, opened, closed, reports, listener, selections, sessions;

const serial = {
    async requestPort(options) {
        assert.deepEqual(options, {filters: [usb]});
        assert.equal(++selections, 1, 'Confirmation must reuse the reviewed port');
        assert(!opened, 'A job must use a single port session');
        let reader;
        return {
            getInfo() { return mode === 'wrong' || (closed && mode === 'changed_port') ? {} : usb; },
            async open(opts) {
                assert(!opened || closed, 'The previous session must be closed before confirmation');
                if (closed && mode === 'unplugged') throw new DOMException('Disconnected', 'NetworkError');
                sessions++;
                closed = false;
                assert.deepEqual(opts, {baudRate: 115200, dataBits: 8, stopBits: 1, parity: 'none', flowControl: 'none'});
                opened = true;
                this.readable = new ReadableStream({start(c) { reader = c; }});
                this.writable = new WritableStream({
                    write(data) {
                        reports++;
                        if (mode === 'reject') throw new DOMException('Disconnected', 'NetworkError');
                        if (mode === 'pending_write') return stalled();
                        if (mode === 'no_reply') return;
                        if (mode === 'disconnect' && reports === 2) return reader.close();
                        const bytes = fixture.reply(new TextDecoder().decode(data), mode);
                        for (let i = 0; i < bytes.length; i += 3) reader.enqueue(bytes.slice(i, i + 3));
                    }
                });
            },
            async close() {
                assert(!this.readable.locked && !this.writable.locked);
                closed = true;
            }
        };
    }
};

const hid = {
    async requestDevice(options) {
        assert.deepEqual(options, {filters: [raw]});
        if (mode === 'denied') throw new DOMException('Denied', 'NotAllowedError');
        if (mode === 'cancelled') return [];
        const standard = {...raw, collections: [{usagePage: 1, usage: 6}]};
        const device = {
            ...raw, collections: [raw], opened,
            async open() { assert(!opened); opened = true; },
            async close() { closed = true; },
            addEventListener(name, fn) {
                assert.equal(name, 'inputreport');
                assert(!listener);
                listener = fn;
            },
            removeEventListener(name, fn) {
                assert.equal(name, 'inputreport');
                assert.equal(listener, fn);
                listener = undefined;
            },
            async sendReport(id, data) {
                reports++;
                assert.equal(id, 0);
                assert.deepEqual(data, new Uint8Array(32).fill(0xd0));
                if (mode === 'pending_write') return stalled();
                if (mode === 'reject') throw new DOMException('Disconnected', 'NetworkError');
                const bytes = new Uint8Array(40);
                bytes.fill(0x73, 4, 36);
                // Ignore other report IDs and sizes. Respect byteOffset on a valid report.
                listener({reportId: 2, data: new DataView(bytes.buffer, 0, 32)});
                listener({reportId: 0, data: new DataView(bytes.buffer, 0, 31)});
                if (mode !== 'no_reply') listener({reportId: 0, data: new DataView(bytes.buffer, 4, 32)});
            }
        };
        if (mode === 'wrong') return [{...device, productId: 1}];
        if (mode === 'standard_only') return [standard];
        if (mode === 'ambiguous') return [device, device];
        return [standard, device];
    }
};

globalThis.install = (kind, scenario) => {
    console.log(kind, scenario);
    mode = scenario;
    reports = 0;
    selections = sessions = 0;
    opened = mode === 'opened';
    closed = false;
    globalThis.isSecureContext = mode !== 'insecure';
    const navigator = {userActivation: {isActive: mode !== 'inactive'}};
    if (mode !== 'missing') navigator[kind] = kind === 'hid' ? hid : serial;
    Object.defineProperty(globalThis, 'navigator', {configurable: true, value: navigator});
};
globalThis.verify = (expected, count) => {
    assert.equal(opened, expected);
    assert.equal(closed, opened);
    assert.equal(reports, count);
    if (['reopen', 'changed_port', 'unplugged'].includes(mode)) {
        assert.equal(selections, 1);
        assert.equal(sessions, mode === 'reopen' ? 2 : 1);
    }
    assert(!listener);
};

// An unresolved Promise alone does not keep Node alive. Detect hangs explicitly.
const watchdog = setTimeout(() => { throw Error('Transport test stalled'); }, 30000);
fixture.exercise().then(() => require('./backup.cjs')(fixture)).finally(() => clearTimeout(watchdog));
