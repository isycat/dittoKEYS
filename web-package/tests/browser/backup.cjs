'use strict';
// In-memory test fixture only. No browser profile or device is accessed.
const assert = require('node:assert/strict');

module.exports = async ({save_backup: save, next_backup: next, load_backup: load, backup_limit}) => {
    const records = new Map();
    const key = id => id.toString(16).padStart(2, '0').repeat(16);
    let mode, created = false, opens = 0, closes = 0, writes = 0;
    const scenario = name => { mode = name; console.log('recovery', mode); };
    const storage = {
        async persisted() { return mode === 'granted'; },
        async persist() {
            assert.notEqual(mode, 'granted', 'do not ask again for an existing grant');
            if (mode === 'permission error') throw new DOMException('Denied', 'SecurityError');
            return mode !== 'denied';
        }
    };
    Object.defineProperty(globalThis, 'navigator', {configurable: true, value: {storage}});

    function transaction(name, access = 'readonly', options) {
        assert(created);
        assert.equal(name, 'devices');
        if (access === 'readwrite') assert.equal(options.durability, 'strict');
        let querying = false;
        const tx = {
            durability: mode === 'relaxed' ? 'relaxed' : options?.durability,
            objectStore(store) {
                assert.equal(store, name);
                return {
                    getKey(id) {
                        assert.equal(access, 'readonly');
                        assert.match(id, /^[0-9a-f]{32}(-[0-9]{2})?$/);
                        if (!querying) {
                            querying = true;
                            setImmediate(() => tx.oncomplete({target: tx}));
                        }
                        return {result: records.has(id) ? id : undefined};
                    },
                    get(id) {
                        assert.equal(access, 'readonly');
                        assert.match(id, /^[0-9a-f]{32}(-[0-9]{2})?$/);
                        const req = {};
                        setImmediate(() => {
                            req.result = structuredClone(records.get(id));
                            if (mode === 'bad readback' && req.result) req.result[0] ^= 1;
                            tx.oncomplete({target: tx});
                        });
                        return req;
                    },
                    add(data, id) {
                        assert.equal(access, 'readwrite');
                        assert.equal(tx.durability, 'strict');
                        assert(data instanceof Uint8Array);
                        const req = {};
                        const bytes = data.slice();
                        writes++;
                        setImmediate(() => {
                            if (mode === 'other tab') records.set(id, new Uint8Array([99]));
                            if (mode === 'same tab data') records.set(id, bytes);
                            if (records.has(id) || mode === 'quota') {
                                tx.error = new DOMException('Rejected', records.has(id) ? 'ConstraintError' : 'QuotaExceededError');
                                tx.onabort({target: tx});
                                return;
                            }
                            req.result = id;
                            req.onsuccess?.({target: req});
                            // Request success alone must never release the write barrier.
                            setImmediate(() => {
                                records.set(id, bytes);
                                if (mode === 'evicted before readback') records.delete(id);
                                if (mode === 'later writer') records.set(id.slice(0, 32) + '-02', new Uint8Array([57]));
                                tx.oncomplete({target: tx});
                            });
                        });
                        return req;
                    }
                };
            }
        };
        return tx;
    }
    globalThis.indexedDB = {
        open(name, version) {
            assert.equal(name, 'dittoKEYS-recovery');
            assert.equal(version, 1);
            const req = {};
            setImmediate(() => {
                if (mode === 'blocked') return req.onblocked({type: 'blocked'});
                if (mode === 'unavailable') {
                    req.error = new DOMException('Unavailable', 'SecurityError');
                    return req.onerror({target: req});
                }
                opens++;
                req.result = {
                    createObjectStore(name) {
                        assert.equal(name, 'devices');
                        assert(!created);
                        created = true;
                    },
                    transaction,
                    close() { closes++; }
                };
                if (!created) req.onupgradeneeded({target: req});
                req.onsuccess({target: req});
            });
            return req;
        }
    };
    const bytes = new Uint8Array([0, 10, 255, 17]);
    for (const name of ['denied', 'permission error']) {
        scenario(name);
        await assert.rejects(save(1, bytes));
        assert.equal(opens, 0);
    }
    for (const name of ['blocked', 'unavailable', 'relaxed', 'quota']) {
        scenario(name);
        await assert.rejects(save(1, bytes));
        assert.equal(records.size, 0);
    }
    scenario('granted');
    await assert.rejects(load(1), /No local/);
    assert.deepEqual(await save(1, bytes), bytes);
    const count = writes;
    assert.deepEqual(await save(1, bytes), bytes);
    await assert.rejects(save(1, new Uint8Array([12])), /different recovery record/);
    assert.equal(writes, count);
    assert.deepEqual(await load(1), bytes);
    await assert.rejects(load(2), /No local/);
    scenario('denied');
    assert.deepEqual(await load(1), bytes, 'existing backup remains readable');
    scenario('other tab');
    await assert.rejects(save(2, bytes), /different recovery record/);
    assert.deepEqual(await load(2), new Uint8Array([99]));
    scenario('same tab data');
    assert.deepEqual(await save(3, bytes), bytes);
    scenario('evicted before readback');
    await assert.rejects(save(4, bytes), /No local/);
    scenario('bad readback');
    await assert.rejects(save(4, bytes), /different recovery record/);
    assert.deepEqual(records.get(key(4)), bytes);
    scenario('evicted');
    records.clear();
    await assert.rejects(load(1), /No local/);
    scenario('bounds');
    for (const data of [new Uint8Array(), new Uint8Array(backup_limit() + 1)]) {
        await assert.rejects(save(1, data));
        records.set(key(1), data);
        await assert.rejects(load(1));
    }
    records.set(key(1), 'invalid');
    await assert.rejects(load(1));
    scenario('rotation');
    const newBytes = new Uint8Array([42, 17]);
    assert.deepEqual(await save(7, bytes), bytes);
    await assert.rejects(save(7, newBytes), /different recovery record/);
    assert.deepEqual(await next(7, newBytes), newBytes);
    assert.deepEqual(await load(7), newBytes);
    assert.deepEqual(records.get(key(7)), bytes);
    assert.deepEqual(records.get(key(7) + '-01'), newBytes);
    const after = writes;
    assert.deepEqual(await next(7, newBytes), newBytes);
    assert.deepEqual(await save(7, newBytes), newBytes);
    await assert.rejects(save(7, bytes));
    assert.equal(writes, after);
    scenario('other tab');
    await assert.rejects(next(7, bytes), /different recovery record/);
    assert.deepEqual(records.get(key(7) + '-01'), newBytes);
    assert(!records.has(key(7) + '-03'));
    scenario('rotation setup');
    await save(8, bytes);
    scenario('later writer');
    await assert.rejects(next(8, newBytes), /changed/);
    assert.deepEqual(await load(8), new Uint8Array([57]));
    scenario('corruption and gaps');
    records.set(key(7) + '-02', new Uint8Array());
    await assert.rejects(load(7), /empty/);
    await assert.rejects(next(7, bytes), /empty/);
    records.delete(key(7) + '-01');
    await assert.rejects(load(7), /incomplete/);
    await assert.rejects(next(7, bytes), /incomplete/);
    scenario('history full');
    records.set(key(9), bytes);
    for (let i=1; i<64; i++) records.set(key(9) + '-' + String(i).padStart(2, '0'), new Uint8Array([i]));
    assert.deepEqual(await load(9), new Uint8Array([63]));
    await assert.rejects(next(9, newBytes), /full/);
    assert(!records.has(key(9) + '-64'));
    assert.equal(opens, closes);
};
