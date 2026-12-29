// Driven checks for the packaged WASM app. Run via display.mjs --behaviour.
// Input is confined to the isolated browser. Read only composited screenshots.
import assert from "node:assert/strict";
import {writeFile} from "node:fs/promises";
import {setTimeout as delay} from "node:timers/promises";

export async function check({call, evaluate, signal, host, errors, screenshot}) {
    const wait = ms => delay(ms, null, {signal});
    const mouse = (type, x, y, options) => call("Input.dispatchMouseEvent", {type, x, y, ...options});
    const press = async (x, y) => {
        await mouse("mouseMoved", x, y);
        await mouse("mousePressed", x, y, {button:"left", clickCount:1});
    };
    const release = (x, y) => mouse("mouseReleased", x, y, {button:"left", clickCount:1});
    async function tap(x, y) {
        await press(x, y);
        await release(x, y);
        await wait(180);
    }
    async function drag(x, y, dx, dy, pauseMidway = 0) {
        await press(x, y);
        for (let step = 1; step <= 6; step++) {
            await mouse("mouseMoved", x + Math.round(dx * step / 6), y + Math.round(dy * step / 6),
                {button:"left", buttons:1});
            await wait(step === 3 && pauseMidway ? pauseMidway : 70);
        }
    }
    async function key(key, modifiers = 0) {
        const code = /^[a-z]$/.test(key) ? "Key" + key.toUpperCase() :
            /^\d$/.test(key) ? "Digit" + key : key === "+" ? "Equal" : key;
        for (const type of ["keyDown", "keyUp"]) {
            const text = type === "keyDown" && key.length === 1 && !modifiers ? key : "";
            await call("Input.dispatchKeyEvent", {type, key, code, text, modifiers});
        }
        await wait(80);
    }
    async function replace(text) {
        await call("Input.dispatchKeyEvent", {type:"rawKeyDown", key:"Control", code:"ControlLeft", modifiers:2});
        await key("a",2);
        await call("Input.dispatchKeyEvent", {type:"keyUp", key:"Control", code:"ControlLeft"});
        await call("Input.insertText", {text});
        await wait(300);
    }
    // A check runs inside the browser and must not reference Node variables.
    async function expect(name, check) {
        for (let attempt = 0; attempt < 50; attempt++) {
            await wait(115);
            assert.deepEqual(errors, []);
            if (!await evaluate('document.querySelector("canvas")?.width === 1280 && !document.querySelector("output")'))
                continue;
            const frame = await screenshot(check);
            if (frame.values) {
                console.log(name);
                return;
            }
            if (attempt === 49)
                await writeFile("target/web-behaviour-failure.png", Buffer.from(frame.data,"base64"));
        }
        assert.fail(name);
    }

    await call("Emulation.setDeviceMetricsOverride", {width:1280, height:900, deviceScaleFactor:1, mobile:false});
    // Supply this page with an asynchronous clipboard containing only a
    // test string. Never read or replace the machine's clipboard.
    await call("Page.addScriptToEvaluateOnNewDocument", {source:`
        Object.defineProperty(navigator, "clipboard", {value:Object.freeze({
            readText: async () => "home",
            writeText: async () => {}
        })});
    `});
    await call("Page.navigate", {url:"http://" + host + "/?scale=1"});
    await expect("Keymap ready", ({red}) => red(130,132) > 160 && red(124,175) > 160);
    await tap(580,642);
    await key("F6");
    await wait(220);
    await expect("F6 leaves the selected key alone", ({red}) => red(124,175) > 160);
    await key("Enter");
    const menuOpen = ({red}) => red(220,60) > 65 && red(220,124) < 30 && red(220,252) < 30;
    await expect("F6 from Search focuses the title menu", menuOpen);
    await key("t");
    await expect("T highlights Typing", ({red}) => red(220,124) > 65);
    await key("Enter");
    await expect("Enter opens Typing", ({red}) => red(21,245) > 65 && red(21,114) < 35);
    await tap(44,118);
    await expect("Keymap reopens", ({red}) => red(124,175) > 160);
    await tap(128,18);
    await expect("Pointer opens title menu", menuOpen);
    await key("ArrowUp");
    await expect("Up highlights Firmware tools", ({red}) => red(245,316) > 65);
    await mouse("mouseMoved",192,248);
    await wait(120);
    await mouse("mouseMoved",196,250);
    await expect("Pointer shifts highlight to Device", ({red}) =>
        red(220,252) > 32 && red(245,316) < 30);
    await key("Escape");
    await expect("Escape closes title menu", ({red}) => red(124,175) > 160);

    // The Home filter leaves exactly one chip. The focus ring on the board
    // must not follow letters typed into Search keys.
    await tap(580,642);
    for (const ch of "home") await key(ch);
    await expect("Search filters keys without changing selection", ({red}) =>
        red(124,175) > 160 && red(550,680) > 38 && red(630,680) < 33);
    await key("Escape");
    await expect("Escape clears search and keeps focus", ({red}) =>
        red(630,680) > 38 && red(666,629) > 160);
    await key("Escape");
    await expect("Second Escape leaves search", ({red}) => red(666,629) < 150);
    // At this size the title menu ends above the A key. The picker
    // buttons are outside it too, but are allowed to switch menus.
    await tap(128,18);
    await expect("Title menu opens above the board", menuOpen);
    await mouse("mouseMoved",260,378);
    await wait(180);
    await tap(260,378);
    await expect("Outside press dismisses without selecting A", ({red}) =>
        red(124,175) > 160 && red(220,60) < 65);
    await tap(128,18);
    await expect("Title menu reopens", menuOpen);
    await mouse("mouseMoved",945,645);
    await expect("Keys trigger lights up beside the menu", ({red}) => red(924,639) > 35);
    await tap(945,645);
    await expect("One press switches from title to Keys", ({red}) =>
        red(124,175) > 160 && red(1090,685) < 33 && red(1090,782) < 33);
    await tap(945,645);
    await expect("Keys button dismisses its own menu", ({red}) => red(1090,782) > 36);
    await tap(945,645);
    await expect("Keys menu opens", ({red}) => red(1090,685) < 33 && red(1090,782) < 33);
    await key("ArrowDown");
    await expect("Arrow enters Keys menu", ({red}) => red(1090,685) > 65);
    await key("n");
    await expect("N highlights Navigation", ({red}) => red(1090,685) < 40 && red(1090,782) > 65);
    await key("Escape");
    await expect("Escape closes Keys menu", ({red}) => red(1090,782) < 60);
    await tap(580,642);
    await mouse("mousePressed",580,642,{button:"right", clickCount:1});
    await mouse("mouseReleased",580,642,{button:"right", clickCount:1});
    // With no selection, Paste is the sole enabled item. The menu's
    // right edge covers the keyboard chips in the three rows below.
    await expect("Right click opens field menu", ({red,ink}) =>
        ink(595,710,50,24) > 18 && [686,721,754].every(y => red(680,y) < 30));
    await tap(621,726);
    await expect("Paste filters the palette to Home", ({red}) =>
        red(550,680) > 38 && red(630,680) < 33 && red(666,629) > 160);
    await key("Enter");
    await expect("Enter leaves Search and keeps the filter", ({red}) =>
        red(630,680) < 33 && red(666,629) < 150);

    // In the Pause editor, the length of the fill below the number shows
    // the committed delay. The right edge is at x=344 for 300 ms.
    await tap(44,180);
    await tap(296,117);
    // At rest the dark theme composites its 63% line over the 52% fill.
    // Hover and drag brighten the line, so test the extent separately.
    const original = ({red}) => red(340,744) > 130 && red(350,744) < 50;
    await expect("Resting field has a filled body and a two-pixel line", ({red}) =>
        Math.abs(red(340,740) - 49) <= 2 && Math.abs(red(340,744) - 137) <= 2 &&
        Math.abs(red(340,743) - 137) <= 2 && red(340,745) < 35);
    await expect("Pause starts at 300 ms", original);
    await drag(390,731,60,0);
    await expect("Dragging edits the number", ({red}) => red(370,744) > 160);
    await key("Escape");
    await release(450,731);
    await expect("Escape cancels the drag", original);
    await drag(390,731,60,0);
    await release(450,731);
    await expect("Releasing commits the number", ({red}) => red(370,744) > 130);
    await tap(1183,21);
    await expect("Undo reverses the whole drag", original);
    await tap(340,731);
    await expect("Number field has focus", ({red}) => red(367,715) > 160);
    await replace("400+50");
    await key("Tab");
    // The reset action takes space from the field once the setting changes.
    // The preview scale stays fixed at 1.20 seconds across 633 pixels.
    await expect("Tab commits 450 ms and moves focus to the preview button", ({red}) =>
        red(845,659) > 50 && red(860,659) < 48 && red(712,607) > 160 && red(106,730) > 180);
    await tap(343,731);
    await expect("Refocus committed delay before stepping", ({red}) =>
        red(367,715) > 160 && red(712,607) < 150);
    await call("Input.dispatchKeyEvent", {type:"rawKeyDown", key:"Shift", code:"ShiftLeft", modifiers:8});
    await key("ArrowDown",8);
    await call("Input.dispatchKeyEvent", {type:"keyUp", key:"Shift", code:"ShiftLeft"});
    await wait(300);
    await key("Enter");
    await expect("Shift + Down steps 100 ms and Enter leaves the field", ({red}) =>
        red(780,659) > 50 && red(824,659) < 48 && red(367,715) < 150);

    await tap(44,308);
    await tap(222,118);
    await expect("Palette visible", ({red}) => red(183,574) > 220);
    await tap(183,574); // Yellow
    await tap(109,498); // Empty space keeps the brush active
    await drag(277,178,180,0);
    await release(457,178);
    await expect("One brush stroke paints F1 through F4", ({red}) =>
        [270,331,392,452].every(x => red(x,191) > 220));
    await tap(1183,21);
    await expect("Undo clears the whole stroke", ({red}) =>
        [270,331,392,452].every(x => red(x,191) < 80));
    // Pausing longer than the old 600 ms timeout must not split a gesture.
    await drag(222,797,90,0,850);
    await release(312,797);
    await expect("Dragging hue changes yellow to magenta", ({red,green}) =>
        red(183,574) > 220 && green(183,574) < 50);
    await tap(1183,21);
    await expect("One undo restores yellow after a paused drag", ({red,green}) =>
        red(183,574) > 220 && green(183,574) > 220);

    // The default colour starts transparent. Change both opacity and hue
    // during the same opening, then check the closed swatch.
    await tap(136,116);
    await tap(1113,665);
    await expect("Colour picker opens", ({red,green}) =>
        red(826,669) > 190 && green(826,669) > 135 && green(861,769) > 200);
    await tap(982,788);
    await tap(860,770);
    await key("Escape");
    await expect("Escape closes the colour picker", ({green}) => green(861,769) < 80);
    await expect("Effect swatch reflects the colour picker", ({red,green}) =>
        red(1053,663) < 135 && green(1053,663) > 200);
    await tap(1183,21);
    await expect("Undo restores the original checkerboard", ({red}) =>
        red(1053,663) > 230 && red(1053,667) < 210);

    await tap(128,18);
    await expect("Title menu opens over Lighting", ({red}) => red(220,156) > 65 && red(220,252) < 30);
    await tap(184,282);
    await expect("Hardware layout starts with Esc selected", ({red,ink}) =>
        red(176,216) > 160 && red(293,216) < 55 && ink(881,108,15,16) === 0);
    // “escape” extends past both sides of the shorter “esc” label. The
    // layout has its own undo/redo buttons in the row below the title bar.
    await tap(251,752);
    await replace("escape");
    await tap(302,225);
    await expect("F1 selected and previous key ID staged", ({red,ink}) =>
        red(176,216) < 55 && red(293,216) > 160 && ink(881,108,15,16) > 10 &&
        ink(168,222,11,15) > 10 && ink(205,222,11,15) > 10 &&
        ink(220,742,18,16) > 8 && ink(240,742,30,16) === 0);
    await tap(889,118);
    await expect("Layout undo restores Esc and keeps F1 selected", ({red,ink}) =>
        red(293,216) > 160 && ink(881,108,15,16) === 0 && ink(920,108,15,16) > 10 &&
        ink(168,222,11,15) === 0 && ink(205,222,11,15) === 0);
}
