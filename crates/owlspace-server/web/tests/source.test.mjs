import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import { test } from "node:test";
import { URL } from "node:url";
import ts from "typescript";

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

test("source audit reads TSX syntax, not comments, strings or arbitrary type fields", () => {
  const safe =
    'const message = "<select> or style ="; // <style>\n<Picker type="file" />;';
  assert.deepEqual(jsxViolations("example.tsx", safe), []);
  const unsafe = `<><select /><style /><div style={{ color: "red" }} /><input type={"file"} /></>`;
  assert.equal(jsxViolations("example.tsx", unsafe).length, 4);
});

test("the Experience remount key is identity, not authority generation", async () => {
  const source = await readFile(new URL("App.tsx", src), "utf8");
  const file = ts.createSourceFile(
    "App.tsx",
    source,
    ts.ScriptTarget.Latest,
    true,
    ts.ScriptKind.TSX,
  );
  const app = file.statements.find(
    (node) => ts.isFunctionDeclaration(node) && node.name?.text === "App",
  );
  assert.ok(app?.body);
  const declaration = app.body.statements.find(ts.isVariableStatement)
    ?.declarationList.declarations[0];
  assert.equal(
    declaration.initializer.expression.getText(file),
    "useIdentityEpoch",
  );
  const experience = app.body.statements.find(ts.isReturnStatement)?.expression;
  assert.equal(experience.tagName.getText(file), "Experience");
  const key = experience.attributes.properties.find(
    (attribute) =>
      ts.isJsxAttribute(attribute) && attribute.name.getText(file) === "key",
  );
  assert.equal(
    key.initializer.expression.getText(file),
    declaration.name.getText(file),
  );
});
