import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import { test } from "node:test";
import { URL } from "node:url";
import { act, createElement, isValidElement } from "react";
import ts from "typescript";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

const src = new URL("../src/", import.meta.url);

function jsxViolations(name, source) {
  const file = ts.createSourceFile(
    name,
    source,
    ts.ScriptTarget.Latest,
    true,
    ts.ScriptKind.TSX,
  );
  const violations = [];
  function visit(node) {
    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
      const tag = node.tagName.getText(file);
      if (tag === "select" || tag === "style")
        violations.push([tag, node.getStart(file)]);
      for (const attribute of node.attributes.properties) {
        if (!ts.isJsxAttribute(attribute)) continue;
        const name = attribute.name.getText(file);
        const literal =
          attribute.initializer && ts.isJsxExpression(attribute.initializer)
            ? attribute.initializer.expression
            : attribute.initializer;
        if (
          name === "style" ||
          (tag === "input" &&
            name === "type" &&
            literal &&
            ts.isStringLiteralLike(literal) &&
            literal.text === "file")
        )
          violations.push([name, attribute.getStart(file)]);
      }
    }
    ts.forEachChild(node, visit);
  }
  visit(file);
  return violations
    .filter(
      ([name]) =>
        name !== "type" || file.fileName !== "components/ui/FilePicker.tsx",
    )
    .map(
      ([reason, position]) =>
        `${file.fileName}:${file.getLineAndCharacterOfPosition(position).line + 1} ${reason}`,
    );
}

test("source has no native selects, inline style, or unwrapped file pickers", async () => {
  for (const name of (await readdir(src, { recursive: true })).filter((file) =>
    file.endsWith(".tsx"),
  )) {
    const source = await readFile(new URL(name, src), "utf8");
    assert.deepEqual(jsxViolations(name, source), []);
  }
});

test("surface CSS does not override shared Button borders", async () => {
  const surfaces = new URL("styles/surfaces/", src);
  for (const name of await readdir(surfaces, { recursive: true })) {
    if (!name.endsWith(".css")) continue;
    const css = (await readFile(new URL(name, surfaces), "utf8")).replace(
      /\/\*[\s\S]*?\*\//g,
      "",
    );
    for (const [, selector, declarations] of css.matchAll(
      /([^{}]+)\{([^{}]*)\}/g,
    )) {
      if (!/(^|[\s,>+~(])\.button\b(?!-)/.test(selector)) continue;
      assert.doesNotMatch(
        declarations,
        /(?:^|;)\s*border(?:-[\w-]+)?\s*:/,
        `${name}: ${selector.trim()}`,
      );
    }
  }
});

test("source audit reads TSX syntax, not comments, strings or arbitrary type fields", () => {
  const safe =
    'const message = "<select> or style ="; // <style>\n<Picker type="file" />;';
  assert.deepEqual(jsxViolations("example.tsx", safe), []);
  const unsafe = `<><select /><style /><div style={{ color: "red" }} /><input type={"file"} /></>`;
  assert.equal(jsxViolations("example.tsx", unsafe).length, 4);
});

test("App keeps its remount key on permission changes and replaces it on account changes", async (t) => {
  const session = {
    account_id: "alice",
    csrf_token: "session-proof",
    organizations: [{ organization_id: "org", role: "admin", workspaces: [] }],
  };
  const { vite, root } = await lifecycleHarness(t, {
    fetch: async (request) => {
      assert.equal(new URL(request.url).pathname, "/api/browser/auth/session");
      return globalThis.Response.json(session);
    },
  });
  const { App } = await vite.ssrLoadModule("/src/App.tsx");
  const { revalidateSession, authorityGeneration, queryClient } =
    await vite.ssrLoadModule("/src/api/session.ts");

  // Read the real element without mounting the router or the rest of the app.
  let key;
  function Probe() {
    const experience = App();
    assert.ok(isValidElement(experience));
    key = experience.key;
    return null;
  }
  async function render() {
    await act(async () => {
      await revalidateSession();
      root.render(createElement(Probe));
    });
    return key;
  }

  try {
    const initialKey = await render();
    assert.notEqual(initialKey, null);
    const initialAuthority = authorityGeneration();
    session.organizations[0].role = "member";
    assert.equal(await render(), initialKey);
    assert.ok(authorityGeneration() > initialAuthority);

    session.account_id = "bob";
    // The identity subscription must rerender App without another root.render().
    await act(async () => {
      await revalidateSession();
    });
    assert.notEqual(key, initialKey);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});
