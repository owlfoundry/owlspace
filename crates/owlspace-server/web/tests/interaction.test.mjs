import assert from "node:assert/strict";
import { test } from "node:test";
import { isComposingKey } from "../src/components/ui/ime.ts";
import { copyText } from "../src/components/ui/clipboard.ts";
import { createChunkRecovery } from "../src/recovery.ts";
import { formatBytes } from "../src/api/format.ts";
import { draftLocked } from "../src/components/ui/draft-lock.ts";
import { commandPaletteShortcut } from "../src/shell/keyboard.ts";

test("copy returns failure when the browser has no clipboard", async () => {
  assert.equal(await copyText({}, "owlspace"), false);
});

test("copy returns failure when the clipboard throws synchronously", async () => {
  const clipboard = {
    writeText() {
      throw new Error("Clipboard unavailable");
    },
  };
  assert.equal(await copyText({ clipboard }, "owlspace"), false);
});

test("copy returns failure when the browser rejects the write", async () => {
  const clipboard = {
    writeText: async () => {
      throw new Error("Clipboard denied");
    },
  };
  assert.equal(await copyText({ clipboard }, "owlspace"), false);
});

test("copy writes the exact command and preserves the clipboard receiver", async () => {
  const clipboard = {
    async writeText(text) {
      assert.equal(this, clipboard);
      assert.equal(text, "owlspace status\n");
    },
  };
  assert.equal(await copyText({ clipboard }, "owlspace status\n"), true);
});

const controlK = {
  key: "k",
  ctrlKey: true,
  metaKey: false,
  defaultPrevented: false,
  repeat: false,
  isComposing: false,
};

test("command palette shortcut stays out of other dialogs but can close its own", () => {
  assert.equal(commandPaletteShortcut(controlK, []), true);
  assert.equal(commandPaletteShortcut(controlK, ["command-palette"]), true);
  assert.equal(commandPaletteShortcut(controlK, [undefined]), false);
  assert.equal(
    commandPaletteShortcut(controlK, ["command-palette", undefined]),
    false,
  );
  assert.equal(commandPaletteShortcut(controlK, ["navigation"]), false);
  assert.equal(
    commandPaletteShortcut(
      { ...controlK, ctrlKey: false, metaKey: true, key: "K" },
      [],
    ),
    true,
  );
  for (const flag of ["defaultPrevented", "repeat", "isComposing"])
    assert.equal(
      commandPaletteShortcut({ ...controlK, [flag]: true }, []),
      false,
    );
});

test("mutation and revision review independently lock draft submission", () => {
  assert.equal(draftLocked(false), false);
  assert.equal(draftLocked(true), true);
  assert.equal(draftLocked(false, true), true);
  assert.equal(draftLocked(true, true), true);
  assert.equal(draftLocked(false, false), false);
});

test("active Chinese composition does not accept a command or picker option", () => {
  assert.equal(
    isComposingKey({
      key: "Enter",
      nativeEvent: { isComposing: true },
      keyCode: 13,
    }),
    true,
  );
  assert.equal(
    isComposingKey({
      key: "Enter",
      nativeEvent: { isComposing: false },
      keyCode: 229,
    }),
    true,
  );
  assert.equal(
    isComposingKey({
      key: "Enter",
      nativeEvent: { isComposing: false },
      keyCode: 13,
    }),
    false,
  );
});

test("the preload recovery signal notifies listeners once without canceling Vite's error event", () => {
  const events = new globalThis.EventTarget();
  const signal = createChunkRecovery(events);
  const stop = signal.listen();
  let notices = 0;
  const unsubscribe = signal.subscribe(() => notices++);
  const fail = new globalThis.Event("vite:preloadError", { cancelable: true });
  assert.equal(signal.snapshot(), false);
  assert.equal(events.dispatchEvent(fail), true); // Vite may still reject the import into the boundary.
  events.dispatchEvent(new globalThis.Event("vite:preloadError"));
  assert.equal(signal.snapshot(), true);
  assert.equal(notices, 1);
  unsubscribe();
  stop();
});

test("byte counts use explicit locale and maintain binary units", () => {
  for (const locale of ["en", "zh"]) {
    assert.equal(formatBytes(0, locale), "0 B");
    assert.equal(formatBytes(1536, locale), "1.5 KiB");
    assert.equal(formatBytes(1024 ** 4, locale), "1 TiB");
    assert.equal(formatBytes(1024 ** 6, locale), "1,024 PiB");
  }
});
