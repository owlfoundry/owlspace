import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath, URL } from "node:url";
import { test } from "node:test";
import ts from "typescript";

const root = new URL("../src/", import.meta.url);
const attributes = new Set([
  "aria-label",
  "alt",
  "description",
  "detail",
  "emptyLabel",
  "hint",
  "kicker",
  "label",
  "pendingLabel",
  "placeholder",
  "submitLabel",
  "title",
]);
// Commands, product names, protocol terms, sample URLs and display shortcuts
// are not user-facing prose. Everything else in visible JSX is catalog text.
const technical = new Set([
  "APT ·",
  "Ctrl K",
  "HTTP",
  "OwlSpace",
  "SHA-256",
  "mcp",
  "npm ·",
  "pip",
  "https://agents.example.net/service",
  "https://hooks.example.com/owlspace",
  "owlspace project add",
  "owlspace-server admin grant-owner --help",
]);

test("pages, shell, and reusable controls do not render English JSX literals", () => {
  const files = readdirSync(root, { recursive: true }).filter(
    (path) =>
      path.endsWith(".tsx") &&
      /^(pages\/|shell\/|components\/|App\.tsx$|theme\.tsx$)/.test(path),
  );
  const leaks = [];
  for (const relative of files) {
    const path = new URL(relative, root);
    const source = ts.createSourceFile(
      fileURLToPath(path),
      readFileSync(path, "utf8"),
      ts.ScriptTarget.Latest,
      true,
      ts.ScriptKind.TSX,
    );
    const check = (node) => {
      const text = node.text.trim().replace(/\s+/g, " ");
      if (/[A-Za-z]{2}/.test(text) && !technical.has(text)) {
        const { line } = source.getLineAndCharacterOfPosition(
          node.getStart(source),
        );
        leaks.push(`${relative}:${line + 1} ${text}`);
      }
    };
    function visit(node) {
      if (ts.isJsxText(node)) check(node);
      if (
        ts.isJsxAttribute(node) &&
        attributes.has(node.name.getText(source)) &&
        node.initializer &&
        ts.isStringLiteral(node.initializer)
      )
        check(node.initializer);
      if (
        ts.isJsxExpression(node) &&
        node.expression &&
        (!ts.isJsxAttribute(node.parent) ||
          attributes.has(node.parent.name.getText(source)))
      ) {
        function rendered(expression) {
          if (ts.isStringLiteral(expression)) check(expression);
          else if (ts.isConditionalExpression(expression)) {
            rendered(expression.whenTrue);
            rendered(expression.whenFalse);
          } else if (ts.isParenthesizedExpression(expression))
            rendered(expression.expression);
          else if (
            ts.isBinaryExpression(expression) &&
            [
              ts.SyntaxKind.AmpersandAmpersandToken,
              ts.SyntaxKind.QuestionQuestionToken,
              ts.SyntaxKind.BarBarToken,
            ].includes(expression.operatorToken.kind)
          )
            rendered(expression.right);
        }
        rendered(node.expression);
      }
      ts.forEachChild(node, visit);
    }
    visit(source);
  }
  assert.deepEqual(leaks, []);
});
