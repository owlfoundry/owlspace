import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { URL } from "node:url";
import { test } from "node:test";
import {
  LABEL_SWATCHES,
  labelSwatch,
  validLabelHex,
} from "../src/lib/labelColor.ts";

test("each of the ten persisted swatches round-trips regardless of hex casing", () => {
  assert.equal(Object.keys(LABEL_SWATCHES).length, 10);
  assert.equal(new Set(Object.values(LABEL_SWATCHES)).size, 10);
  for (const [bucket, hex] of Object.entries(LABEL_SWATCHES)) {
    assert.match(hex, /^#[0-9A-F]{6}$/);
    assert.equal(labelSwatch(hex), bucket);
    assert.equal(labelSwatch(hex.toLowerCase()), bucket);
  }
});

test("arbitrary saved colors use adjacent hue buckets and gray falls back to slate", () => {
  const examples = {
    "#07AAA3": "teal",
    "#3E7AFE": "blue",
    "#5E52DE": "indigo",
    "#A343FF": "violet",
    "#EA2289": "pink",
    "#F00909": "crimson",
    "#FF0031": "crimson",
    "#FF6A09": "orange",
    "#FFD600": "amber",
    "#11BB4D": "emerald",
    "#808080": "slate",
    "#15202B": "slate",
  };
  for (const [hex, expected] of Object.entries(examples)) {
    assert.equal(labelSwatch(hex), expected, hex);
  }
  for (const invalid of [
    "",
    "blue",
    "#bbb",
    "#bad-00",
    "#d3ce1b00",
    " #dead00",
    "url(test)",
  ])
    assert.equal(labelSwatch(invalid), "slate", invalid);
});

function luminance(hex) {
  const rgb = [1, 3, 5].map((index) => {
    const value = Number.parseInt(hex.slice(index, index + 2), 16) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722;
}
function contrast(foreground, background) {
  const a = luminance(foreground);
  const b = luminance(background);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

test("all CSS swatches meet AA text contrast in either theme", () => {
  const tokens = readFileSync(
    new URL("../src/styles/tokens.css", import.meta.url),
    "utf8",
  );
  for (const bucket of Object.keys(LABEL_SWATCHES)) {
    const body = tokens.match(
      new RegExp(`\\[data-swatch="${bucket}"\\][^{]*\\{([^}]+)\\}`),
    )?.[1];
    assert.ok(body, bucket);
    const colors = (part) => {
      const pair = body.match(
        new RegExp(
          `--swatch-${part}: light-dark\\((#[0-9a-f]{6}), (#[0-9a-f]{6})\\);`,
          "i",
        ),
      );
      assert.ok(pair, `${bucket}.${part}`);
      return pair.slice(1);
    };
    const bg = colors("bg");
    const ink = colors("ink");
    const dot = colors("dot");
    colors("border");
    for (const [i, theme] of ["light", "dark"].entries()) {
      assert.ok(
        contrast(ink[i], bg[i]) >= 4.5,
        `${bucket} ${theme} text contrast`,
      );
      assert.ok(
        contrast(dot[i], bg[i]) >= 3,
        `${bucket} ${theme} dot contrast`,
      );
    }
  }
});

test("external SVG fill accepts only a complete RGB hex color", () => {
  for (const value of ["#19aF0c", "#000000", "#ffffff"])
    assert.equal(validLabelHex(value), true, value);
  for (const value of [
    "#ffffff\n",
    "#banana",
    "#fafafafa",
    "#f0f",
    "currentColor",
    "url(https://example.test/paint)",
    '#19af0c" onload="',
  ])
    assert.equal(validLabelHex(value), false, value);
});
