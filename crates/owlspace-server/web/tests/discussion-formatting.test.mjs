import assert from "node:assert/strict";
import { test } from "node:test";
import { act, createElement as h, useState } from "react";
import { commandPaletteShortcut } from "../src/shell/keyboard.ts";
import {
  continueMarkdownLine,
  formatMarkdown,
  isComposing,
  markdownShortcut,
  markdownShortcutLabel,
} from "../src/pages/discussions/markdown-edit.ts";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

const key = {
  key: "b",
  code: "KeyB",
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  isComposing: false,
  keyCode: 0,
  defaultPrevented: false,
  repeat: false,
};

test("emphasis wraps and unwraps the selected UTF-16 range, leaving it selected", () => {
  const bold = formatMarkdown("a 猫 b", 1, 4, "bold");
  assert.deepEqual(bold, { value: "a **猫** b", start: 4, end: 5 });
  const both = formatMarkdown(bold.value, bold.start, bold.end, "italic");
  assert.deepEqual(both, { value: "a ***猫*** b", start: 5, end: 6 });
  assert.deepEqual(
    formatMarkdown(both.value, both.start, both.end, "italic"),
    bold,
  );
  const italic = { value: "a *猫* b", start: 3, end: 4 };
  assert.deepEqual(
    formatMarkdown(both.value, both.start, both.end, "bold"),
    italic,
  );
  assert.deepEqual(
    formatMarkdown(italic.value, italic.start, italic.end, "bold"),
    both,
  );
  assert.deepEqual(formatMarkdown(bold.value, bold.start, bold.end, "bold"), {
    value: "a 猫 b",
    start: 2,
    end: 3,
  });
  assert.deepEqual(formatMarkdown("say ", 4, 4, "bold"), {
    value: "say ****",
    start: 6,
    end: 6,
  });
  const struck = formatMarkdown("a 猫 b", 1, 4, "strikethrough");
  assert.deepEqual(struck, { value: "a ~~猫~~ b", start: 4, end: 5 });
  assert.deepEqual(
    formatMarkdown(struck.value, struck.start, struck.end, "strikethrough"),
    {
      value: "a 猫 b",
      start: 2,
      end: 3,
    },
  );
  assert.deepEqual(formatMarkdown("say ", 4, 4, "strikethrough"), {
    value: "say ~~~~",
    start: 6,
    end: 6,
  });
});

test("formatting keeps untouched text and builds valid blocks and editable link destinations", () => {
  const body = "Before\nFirst\nSecond\nAfter";
  assert.equal(
    formatMarkdown(body, 8, 20, "list").value,
    "Before\n- First\n- Second\nAfter",
  );
  assert.equal(
    formatMarkdown(body, 8, 20, "quote").value,
    "Before\n> First\n> Second\nAfter",
  );
  const link = formatMarkdown("See [notes] here", 4, 11, "link");
  assert.equal(link.value, "See [\\[notes\\]](https://) here");
  assert.equal(link.value.slice(link.start, link.end), "https://");
  const inline = formatMarkdown("Use `a` now", 4, 7, "code");
  assert.equal(inline.value, "Use `` `a` `` now");
  assert.equal(inline.value.slice(inline.start, inline.end), "`a`");
  const code = formatMarkdown("show ```\n  two now", 5, 14, "codeBlock");
  assert.equal(code.value, "show \n````\n```\n  two\n````\n now");
  assert.equal(code.value.slice(code.start, code.end), "```\n  two");
});

test("all formatting shortcuts accept Apple and Windows/Linux modifiers and both logical and physical keys", () => {
  const formats = [
    ["bold", false, "KeyB", ["b", "B"]],
    ["italic", false, "KeyI", ["i", "I"]],
    ["strikethrough", true, "KeyX", ["x", "X"]],
    ["link", false, "KeyK", ["k", "K"]],
    ["code", false, "KeyE", ["e", "E"]],
    ["codeBlock", true, "KeyE", ["e", "E"]],
    ["quote", true, "Period", [".", ">"]],
    ["list", true, "Digit8", ["8", "*"]],
    ["orderedList", true, "Digit7", ["7", "&"]],
  ];
  for (const platform of ["MacIntel", "Win32", "Linux x86_64"]) {
    const command = platform === "MacIntel";
    const modifier = command ? { metaKey: true } : { ctrlKey: true };
    for (const [format, shiftKey, code, keys] of formats) {
      const event = { ...key, ...modifier, shiftKey };
      for (const k of keys) {
        assert.equal(markdownShortcut({ ...event, code: "", key: k }), format);
      }
      assert.equal(
        markdownShortcut({ ...event, code, key: "Unidentified" }),
        format,
      );
      const k = keys[0].toUpperCase();
      assert.deepEqual(markdownShortcutLabel(format, command), {
        hint: command
          ? `⌘${shiftKey ? "⇧" : ""}${k}`
          : `Ctrl+${shiftKey ? "Shift+" : ""}${k}`,
        aria: `${command ? "Meta" : "Control"}+${shiftKey ? "Shift+" : ""}${k}`,
      });
    }
  }
});

test("plain, mismatched, Alt, and IME keystrokes do not format", () => {
  assert.equal(markdownShortcut(key), undefined);
  for (const extra of [
    { altKey: true },
    { shiftKey: true },
    { isComposing: true },
    { keyCode: 229 },
  ]) {
    assert.equal(
      markdownShortcut({ ...key, ctrlKey: true, ...extra }),
      undefined,
    );
  }
  assert.equal(
    markdownShortcut({ ...key, metaKey: true, code: "KeyX", key: "x" }),
    undefined,
  );
  assert.ok(isComposing({ isComposing: true, keyCode: 13 }));
  assert.ok(isComposing({ isComposing: false, keyCode: 229 }));
  assert.ok(!isComposing({ isComposing: false, keyCode: 13 }));
});

test("Shift+Enter continues bullets, numbered lists, and quotes, and clears an empty prefix", () => {
  for (const [body, next] of [
    ["- Item", "- "],
    ["  * Item", "  * "],
    ["9. Item", "10. "],
    ["> Quote", "> "],
  ]) {
    const value = `${body}\n${next}`;
    assert.deepEqual(continueMarkdownLine(body, body.length, body.length), {
      value,
      start: value.length,
      end: value.length,
    });
    assert.deepEqual(continueMarkdownLine(value, value.length, value.length), {
      value: `${body}\n`,
      start: body.length + 1,
      end: body.length + 1,
    });
  }
  assert.deepEqual(continueMarkdownLine("\n- CatDog\nnext", 6, 6), {
    value: "\n- Cat\n- Dog\nnext",
    start: 9,
    end: 9,
  });
  assert.equal(continueMarkdownLine("plain", 5, 5), undefined);
  assert.equal(continueMarkdownLine("- prefix", 1, 1), undefined);
  assert.equal(continueMarkdownLine("- first\nsecond", 3, 10), undefined);
});

test("the formatting group is visible at mount and the textarea owns Command/Control+K", async (t) => {
  const dom = createTestDom();
  const { vite, root } = await lifecycleHarness(
    t,
    { navigator: { platform: "MacIntel", userAgent: "Mozilla/5.0" } },
    { dom },
  );
  const { useDiscussionFormatting } = await vite.ssrLoadModule(
    "/src/pages/discussions/Formatting.tsx",
  );
  function Editor() {
    const [value, change] = useState("");
    const formatting = useDiscussionFormatting(value, change, false);
    return h(
      "div",
      null,
      formatting.tools,
      h("textarea", {
        ...formatting.textarea,
        value,
        maxLength: 16384,
        onKeyDown: formatting.onKeyDown,
        onChange: ({ currentTarget }) => change(currentTarget.value),
      }),
    );
  }
  try {
    await act(() => root.render(h(Editor)));
    const group = dom.findAll(
      dom.container,
      (el) => el.getAttribute("aria-label") === "Text formatting",
    )[0];
    assert.ok(group && !group.hasAttribute("hidden"));
    const buttons = dom.findAll(dom.container, (el) => el.tagName === "BUTTON");
    assert.equal(buttons.length, 9);
    assert.ok(
      buttons.every((button) => button.hasAttribute("aria-keyshortcuts")),
    );
    assert.match(group.textContent, /Strikethrough \(⌘⇧X\)/);
    assert.equal(
      buttons
        .find((el) => el.getAttribute("aria-label") === "Insert link")
        .getAttribute("aria-keyshortcuts"),
      "Meta+K",
    );

    const input = dom.findAll(
      dom.container,
      (el) => el.tagName === "TEXTAREA",
    )[0];
    input.setSelectionRange = (start, end) =>
      Object.assign(input, { selectionStart: start, selectionEnd: end });
    const press = async (value, event) => {
      input.value = value;
      input.setSelectionRange(value.length, value.length);
      await act(() => dom.reactProps(input).onChange({ currentTarget: input }));
      await act(() =>
        dom.reactProps(input).onKeyDown({
          ...event,
          currentTarget: input,
          nativeEvent: event,
          preventDefault() {
            event.defaultPrevented = true;
          },
        }),
      );
    };
    for (const modifier of ["metaKey", "ctrlKey"]) {
      const link = { ...key, [modifier]: true, key: "k", code: "KeyK" };
      assert.equal(commandPaletteShortcut(link, []), true);
      await press("", link);
      assert.equal(input.value, "[](https://)");
      assert.equal(input.selectionStart, 1);
      assert.equal(commandPaletteShortcut(link, []), false);
    }
    const softEnter = { ...key, key: "Enter", code: "Enter", shiftKey: true };
    await press("- 猫", { ...softEnter, isComposing: true });
    assert.equal(input.value, "- 猫");
    await press("- 猫", softEnter);
    assert.equal(input.value, "- 猫\n- ");
    assert.equal(softEnter.defaultPrevented, true);
    assert.equal(input.selectionStart, input.value.length);
  } finally {
    await act(() => root.unmount());
  }
});
