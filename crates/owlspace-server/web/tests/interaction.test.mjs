import assert from "node:assert/strict";
import { test } from "node:test";
import { draftLocked } from "../src/components/ui/draft-lock.ts";
import { commandPaletteShortcut } from "../src/shell/keyboard.ts";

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
