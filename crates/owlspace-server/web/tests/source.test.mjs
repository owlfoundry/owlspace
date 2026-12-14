import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import { test } from "node:test";
import { URL } from "node:url";

const src = new URL("../src/", import.meta.url);

test("source has no native selects, inline style, or unwrapped file pickers", async () => {
  for (const name of (await readdir(src, { recursive: true })).filter((file) =>
    file.endsWith(".tsx"),
  )) {
    const source = await readFile(new URL(name, src), "utf8");
    assert.doesNotMatch(source, /<select\b|<style\b|\sstyle\s*=/, name);
    if (name !== "components/ui/FilePicker.tsx")
      assert.doesNotMatch(source, /\btype=["']file["']/, name);
    else {
      const fileInputs = source.match(
        /<input\b(?:(?!\/>)[\s\S])*?type="file"(?:(?!\/>)[\s\S])*?\/>/g,
      );
      assert.equal(fileInputs?.length, 2);
      for (const input of fileInputs)
        assert.match(input, /className="sr-only"/);
    }
  }
});
