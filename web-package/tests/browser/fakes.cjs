'use strict';
const assert = require('node:assert/strict');
const fixture = require(process.argv[2]);
const via = require(process.argv[3]);
const usb = {usbVendorId: 0x03eb, usbProductId: 0x6124};
const serialBufferSize = 1024 * 1024;
const writtenBySession = [];
const raw = {vendorId: 0x04d8, productId: 0xeed2, usagePage: 0xff60, usage: 0x61};
const stalled = () => new Promise(() => {});
let mode, opened, closed, reports, listener, selections, sessions;
let session;

const serial = {
    async requestPort(options) {
        assert.deepEqual(options, {filters: [usb]});
        if (mode === 'firmware') {
            assert.equal(sessions, 2 * selections, 'Only a new review can open the chooser');
            assert(!opened || closed);
            selections++;
        } else {
            assert.equal(++selections, 1, 'Confirmation must reuse the reviewed port');
            assert(!opened, 'A job must use a single port session');
        }
        let reader;
        return {
            getInfo() { return mode === 'wrong' || (closed && mode === 'changed_port') ? {} : usb; },
            async open(opts) {
                assert(!opened || closed, 'The previous session must be closed before confirmation');
                if (closed && mode === 'unplugged') throw new DOMException('Disconnected', 'NetworkError');
                sessions++;
                closed = false;
                assert.deepEqual(opts, {
                    baudRate: 115200, dataBits: 8, stopBits: 1, parity: 'none',
                    flowControl: 'none', bufferSize: serialBufferSize
                });
                writtenBySession.push(0);
                opened = true;
                this.readable = new ReadableStream({start(c) { reader = c; }});
                this.writable = new WritableStream({
                    write(data) {
                        reports++;
                        if (mode === 'firmware') {
                            writtenBySession[sessions - 1] += data.byteLength;
                            const reply = fixture.monitor_packet(data);
                            for (let i = 0; i < reply.length; i += 61) reader.enqueue(reply.slice(i, i + 61));
                            return;
                        }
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
    async getDevices() {
        if (mode === 'revoked') return [];
        return this.devices();
    },
    async requestDevice(options) {
        assert.deepEqual(options, {filters: [raw]});
        assert.notEqual(mode, 'resume', 'automatic connection must never prompt');
        if (session) assert.equal(++selections, 1);
        if (mode === 'denied') throw new DOMException('Denied', 'NotAllowedError');
        if (mode === 'cancelled') return [];
        return this.devices();
    },
    devices() {
        const standard = {...raw, collections: [{usagePage: 1, usage: 6}]};
        const device = {
            ...raw, productName: mode === 'replacement' ? 'Other' : 'CTRL', collections: [raw], opened,
            async open() { assert(!opened); opened = true; },
            async close() {
                closed = true;
                if (session) session.resolve();
            },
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
                if (session) {
                    await Promise.resolve();
                    const bytes = new Uint8Array(40);
                    bytes.set(sessionReply(data), 4);
                    listener({reportId: 0, data: new DataView(bytes.buffer, 4, 32)});
                    return;
                }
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
    writtenBySession.length = 0;
    opened = mode === 'opened';
    closed = false;
    globalThis.isSecureContext = mode !== 'insecure';
    const navigator = {userActivation: {isActive: !['inactive', 'resume'].includes(mode)}};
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

globalThis.begin_session = scenario => {
    assert(!session);
    install('hid', scenario);
    session = {commands: []};
    session.done = new Promise(resolve => {session.resolve = resolve;});
};
function sessionReply(data) {
    const cmd = data[0];
    session.commands.push(cmd);
    if (mode === 'interruption' && cmd === 0xd4 && data[1] !== 0)
        throw new DOMException('Disconnected', 'NetworkError');
    const reply = (mode === 'via' ? via.via_reply : fixture.native_reply)(data);
    if (mode === 'legacy' && [0xd0, 0xd6].includes(cmd)) reply[28] = 3;
    if (mode === 'bad-readback' && cmd === 0xd3 && session.commands.includes(0xd5)
        && data[1] === 0 && data[2] === 0) reply[4] ^= 1;
    if (cmd === 0xd0) {
        if (mode === 'version') reply[13]++;
        if (mode === 'layout' || (mode === 'changed-layout' && session.commands.includes(0xd3)))
            reply[20] ^= 1;
    }
    return reply;
}
globalThis.session_closed = async () => {
    await session.done;
    const commands = session.commands;
    assert(opened && closed && !listener);
    assert.equal(selections, mode === 'resume' ? 0 : 1);
    if (['via', 'layout', 'version'].includes(mode)) {
        assert.deepEqual(commands, [0xd0]);
    } else {
        const count = cmd => commands.filter(c => c === cmd).length;
        const committed = ['commit', 'bad-readback', 'legacy'].includes(mode);
        const upload = committed || ['stale', 'failed-save'].includes(mode);
        const chunks = Math.ceil(1952 / 28);
        assert.equal(count(0xd7), 1);
        assert.equal(count(0xd3), committed ? 2 * chunks : chunks);
        // The first live edit touches one key and the separate edge paint
        // extension. A second key changes before the first acknowledgement.
        assert.equal(count(0xd4), upload ? chunks : mode === 'live' ? 3 : mode === 'interruption' ? 2 : 0);
        assert.equal(count(0xd5), upload ? 1 : 0);
        assert.equal(count(0xd8), mode === 'live' ? 2 : 0);
    }
    session = undefined;
};

// An unresolved Promise alone does not keep Node alive. Detect hangs explicitly.
const watchdog = setTimeout(() => { throw Error('Transport test stalled'); }, 45000);
const version = new Uint8Array(32);
version[0] = 1;
assert.deepEqual([...via.via_reply(version).slice(0, 3)], [1, 0, 12]);
fixture.session_exercise().then(() => via.exercise_probe()).then(() => fixture.exercise())
    .then(async () => {
        install('serial', 'firmware');
        await fixture.serial_firmware();
        assert.equal(selections, 2);
        assert.equal(sessions, 4);
        assert(closed);
        for (const n of writtenBySession) assert(n > 0 && n < serialBufferSize);
        console.log('Web Serial review, install and restore passed with', reports,
            'stream writes, bytes per session:', writtenBySession);
        for (const fault of ['transient', 'persistent', 'adjacent']) {
            install('serial', 'firmware');
            await fixture.serial_helper_review(fault === 'persistent', fault === 'adjacent');
            assert.equal(selections, 1);
            assert.equal(sessions, 1);
            assert(closed);
            console.log('Web Serial helper corruption', fault, fault === 'transient' ? 'repaired' : 'rejected');
        }
    })
    .then(() => require('./backup.cjs')(fixture)).finally(() => clearTimeout(watchdog));
