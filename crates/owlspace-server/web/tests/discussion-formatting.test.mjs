import assert from "node:assert/strict";
import { test } from "node:test";
import {
  formatMarkdown,
  isComposing,
  markdownShortcut,
} from "../src/pages/discussions/markdown-edit.ts";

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

test("only unshifted Command/Control+B/I format, while composition and legacy IME keys are recognized", () => {
  const event = {
    key: "b",
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
  };
  assert.equal(markdownShortcut(event), undefined);
  assert.equal(markdownShortcut({ ...event, ctrlKey: true }), "bold");
  assert.equal(
    markdownShortcut({ ...event, metaKey: true, key: "I" }),
    "italic",
  );
  assert.equal(
    markdownShortcut({ ...event, ctrlKey: true, altKey: true }),
    undefined,
  );
  assert.equal(
    markdownShortcut({ ...event, metaKey: true, shiftKey: true }),
    undefined,
  );
  assert.ok(isComposing({ isComposing: true, keyCode: 13 }));
  assert.ok(isComposing({ isComposing: false, keyCode: 229 }));
  assert.ok(!isComposing({ isComposing: false, keyCode: 13 }));
});
