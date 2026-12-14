import assert from "node:assert/strict";
import { test } from "node:test";
import { Buffer } from "node:buffer";
import { URL, URLSearchParams } from "node:url";
import {
  agentContextAuthority,
  cancelInstructionConflict,
  contextBase,
  contextQueryKey,
  contextRoutes,
  contextTab,
  instructionEditingLocked,
  instructionIssue,
  instructionItemRoutes,
  instructionMovePlan,
  instructionRoutes,
  instructionWriteFailure,
  nextInstructionPosition,
  renderInstructionXml,
  isMemorySaveConflict,
  markDraftConflict,
  memoryIssue,
  memoryLimits,
  memoryWriteBody,
  packSkillFiles,
  readSkillFile,
  relativePath,
  selectedInstruction,
  skillFilesIssue,
  skillLimits,
  skillOverrides,
} from "../src/api/agent-context-model.ts";
import {
  skillFrontmatterIssue,
  skillTemplate,
} from "../src/api/agent-context-frontmatter.ts";
import { workspaceCapabilities } from "../src/api/capabilities.ts";
import {
  agentContextPath,
  blockAgentContextNavigation,
  resolveWorkspace,
} from "../src/routes.ts";
import { visibleSettings } from "../src/shell/settings.ts";
import { en } from "../src/i18n/en.ts";
import { zh } from "../src/i18n/zh.ts";

const org = { organization_id: "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa" };
const workspace = { workspace_id: "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb" };
const organizations = [{ ...org, workspaces: [workspace] }];

test("sidebar destination and settings deep links resolve without losing the tab", () => {
  for (const tenancy of ["single_organization", "multi_organization"]) {
    for (const [layer, page] of [
      ["personal", null],
      ["workspace", "agent-context"],
      ["organization", "org-agent-context"],
    ]) {
      for (const tab of ["instructions", "skills", "memory"]) {
        const url = new URL(
          agentContextPath(tenancy, org, workspace, layer, tab),
          "http://localhost",
        );
        const route = resolveWorkspace(url.pathname, tenancy, organizations);
        assert.equal(route.section, page ? "settings" : "for-agents");
        assert.equal(route.reference ?? null, page);
        assert.equal(
          contextTab(new URLSearchParams(url.search).get("tab")),
          tab,
        );
      }
    }
  }
  assert.equal(contextTab(null), "instructions");
  assert.equal(contextTab("unknown"), "instructions");
});

test("viewing settings, opening shortcuts, and mutating namespaces use distinct role gates", () => {
  for (const [role, effective_role, lifecycle, suspended, expected] of [
    ["owner", "admin", "active", false, [true, true, true, true, true]],
    ["admin", "viewer", "active", false, [true, true, false, false, true]],
    ["member", "member", "active", false, [true, false, true, true, false]],
    ["member", "viewer", "active", false, [false, false, false, false, false]],
    ["viewer", "viewer", "active", false, [false, false, false, false, false]],
    ["owner", "admin", "archived", false, [true, true, false, false, true]],
    ["owner", "admin", "active", true, [true, true, false, false, false]],
  ]) {
    const organization = { role, suspended };
    const workspace = { effective_role, lifecycle };
    const settings = visibleSettings(
      workspaceCapabilities(organization, workspace),
    ).map(({ page }) => page);
    const personal = agentContextAuthority(organization, workspace, "personal");
    assert.deepEqual(
      [
        settings.includes("agent-context"),
        settings.includes("org-agent-context"),
        personal.workspaceShortcut,
        agentContextAuthority(organization, workspace, "workspace").canWrite,
        agentContextAuthority(organization, workspace, "organization").canWrite,
      ],
      expected,
    );
    assert.equal(personal.organizationShortcut, expected[1]);
    assert.equal(personal.canWrite, role !== "viewer" && !suspended);
  }
});

test("three layers use the applicable Browser API paths and a workspace-independent personal namespace", () => {
  const root = "/api/browser/organizations/{org}";
  assert.deepEqual(instructionRoutes, {
    organization: `${root}/instructions`,
    workspace: `${root}/workspaces/{workspace}/instructions`,
    personal: `${root}/personal/instructions`,
  });
  for (const layer of ["organization", "workspace", "personal"]) {
    const base =
      layer === "workspace" ? `${root}/workspaces/{workspace}` : root;
    assert.deepEqual(contextRoutes[contextBase(layer)], {
      memories: `${base}/memories/{scope}/files`,
      memory: `${base}/memories/{scope}/file`,
      skills: `${base}/skills`,
      skill: `${base}/skills/{skill}`,
    });
    for (const resource of ["memory", "skills", "instructions"]) {
      const left = contextQueryKey(
        { org: "o", account: "a", workspace: "a", layer },
        resource,
      );
      const right = contextQueryKey(
        { org: "o", account: "a", workspace: "b", layer },
        resource,
      );
      assert.equal(
        JSON.stringify(left) === JSON.stringify(right),
        layer !== "workspace",
      );
    }
  }
  assert.notDeepEqual(
    contextQueryKey(
      { org: "o", account: "a", workspace: "w", layer: "personal" },
      "memory",
      "MEMORY.md",
    ),
    contextQueryKey(
      { org: "o", account: "b", workspace: "w", layer: "personal" },
      "memory",
      "MEMORY.md",
    ),
  );
  for (const [layer, route] of Object.entries(instructionRoutes)) {
    assert.equal(instructionItemRoutes[layer], `${route}/{item}`);
  }
});

test("routing locks both tab changes and navigation while dirty drafts only block leaving the path", () => {
  const currentLocation = {
    pathname: "/workspace/settings/agent-context",
    search: "?tab=memory",
  };
  const tab = { ...currentLocation, search: "?tab=skills" };
  const otherQuery = { ...currentLocation, search: "?filter=tracked" };
  const personal = { ...currentLocation, pathname: "/workspace/for-agents" };
  for (const historyAction of ["POP", "PUSH", "REPLACE"]) {
    const blocks = (nextLocation, locked, dirty) =>
      blockAgentContextNavigation(
        { currentLocation, nextLocation, historyAction },
        locked,
        dirty,
      );
    for (const location of [tab, otherQuery, personal]) {
      assert.equal(blocks(location, true, false), true);
      assert.equal(blocks(location, false, false), false);
    }
    assert.equal(blocks(currentLocation, true, true), false);
    assert.equal(blocks(tab, false, true), false);
    assert.equal(blocks(otherQuery, false, true), false);
    assert.equal(blocks(personal, false, true), true);
  }
});

test("every memory save carries exactly one write precondition", () => {
  const value = { path: "ada/notes.md", content: "local draft" };
  const latest = (file) => file?.revision;
  for (const [revision, fence] of [
    [undefined, { create_only: true }],
    [3, { expected_revision: 3 }],
    [latest({ revision: 8 }), { expected_revision: 8 }],
    [latest(null), { create_only: true }],
  ]) {
    const body = memoryWriteBody(value, revision);
    assert.deepEqual(body, { ...value, ...fence });
    assert.notEqual(
      Object.hasOwn(body, "create_only"),
      Object.hasOwn(body, "expected_revision"),
    );
  }
});

test("memory creation and editing conflicts are distinguished from quota errors", () => {
  for (const code of ["memory_exists", "revision_conflict"]) {
    assert.equal(isMemorySaveConflict(409, code), true);
    assert.equal(isMemorySaveConflict(400, code), false);
  }
  assert.equal(isMemorySaveConflict(409, "memory_full"), false);
  assert.equal(isMemorySaveConflict(409, undefined), false);
});

test("memory accepts UTF-8 boundaries and rejects quota growth while allowing shrink", () => {
  const path = `folder/${"é".repeat(252)}x`;
  assert.equal(relativePath(path, memoryLimits.path), true);
  assert.equal(relativePath(`${path}x`, memoryLimits.path), false);
  for (const invalid of [
    "",
    "/x",
    "x/",
    "x//y",
    "x/./y",
    "../x",
    "x\\y",
    "x\u0085y",
  ]) {
    assert.equal(relativePath(invalid, memoryLimits.path), false);
  }
  const full = "é".repeat(128 * 1024);
  assert.equal(memoryIssue("notes.md", full, [], true), undefined);
  assert.equal(memoryIssue("notes.md", `${full}x`, [], true), "memoryFile");
  assert.equal(memoryIssue("notes.md", "a\u0000b", [], true), "memoryFile");
  const empty = Array.from({ length: 500 }, (_, index) => ({
    path: `file-${index}`,
    byte_len: 0,
  }));
  assert.equal(memoryIssue("new", "", empty.slice(1), true), undefined);
  assert.equal(memoryIssue("new", "", empty, true), "memoryCount");
  assert.equal(memoryIssue("file-0", "", empty, true), undefined);
  const nearlyFull = empty
    .slice(0, 32)
    .map((file) => ({ ...file, byte_len: 256 * 1024 }));
  assert.equal(memoryIssue("new", "x", nearlyFull, true), "memoryTotal");
  assert.equal(memoryIssue("file-0", "x", nearlyFull, false), undefined);
  assert.equal(memoryIssue("new", "x", nearlyFull.slice(1), true), undefined);
  assert.equal(memoryLimits.injected, 16 * 1024);
  assert.equal(memoryLimits.summaries, 100);
});

test("conflict transitions preserve exactly the file/package draft and its original revision", () => {
  for (const value of [
    { content: "local memory" },
    [{ path: "SKILL.md", text: "local package" }],
  ]) {
    const draft = { value, revision: 7 };
    const save = markDraftConflict(draft, "save");
    const remove = markDraftConflict(draft, "delete");
    assert.strictEqual(save.value, value);
    assert.strictEqual(remove.value, value);
    assert.equal(save.revision, 7);
    assert.equal(remove.revision, 7);
    assert.equal(save.conflict, "save");
    assert.equal(remove.conflict, "delete");
    assert.equal(draft.conflict, undefined);
  }
});

const text = (path, content = "") => ({ path, kind: "text", text: content });
const starter = text("SKILL.md", skillTemplate("Use this to check a release."));

test("skill validation covers package count, decoded sizes, normalized paths and root metadata", () => {
  assert.equal(skillLimits.count, 100);
  const count = [
    starter,
    ...Array.from({ length: 255 }, (_, i) => text(`references/${i}.md`)),
  ];
  assert.equal(skillFilesIssue(count), undefined);
  assert.equal(skillFilesIssue([...count, text("extra")]), "skillFileCount");
  assert.equal(skillFilesIssue([starter, starter]), "skillDuplicatePath");
  assert.equal(
    skillFilesIssue([starter, text(`a/${"é".repeat(128)}`)]),
    "skillFilePath",
  );
  assert.equal(skillFilesIssue([text("examples/SKILL.md")]), "skillRoot");
  const max = "x".repeat(512 * 1024);
  const withMax = (count) =>
    Array.from({ length: count }, (_, i) => text(`${i}.txt`, max));
  assert.equal(
    skillFilesIssue([starter, text("large", `${max}x`)]),
    "skillFileSize",
  );
  const last = text("last.txt", max.slice(starter.text.length));
  assert.equal(skillFilesIssue([starter, ...withMax(7), last]), undefined);
  assert.equal(
    skillFilesIssue([starter, ...withMax(7), last, text("one-byte.txt", "x")]),
    "skillTotal",
  );
  assert.equal(skillFrontmatterIssue(starter.text), undefined);
  assert.equal(
    skillFrontmatterIssue(
      "---\r\nname: release-ready\r\ndescription: >-\r\n  Ready to release\r\n---\r\n",
    ),
    undefined,
  );
  assert.equal(
    skillFrontmatterIssue("---\nname: two--hyphens\ndescription: Good\n---\n"),
    "skillSlug",
  );
  assert.equal(
    skillFrontmatterIssue(
      `---\nname: ${"x".repeat(65)}\ndescription: Good\n---\n`,
    ),
    "skillSlug",
  );
  assert.equal(
    skillFrontmatterIssue(
      `---\nname: valid\ndescription: ${"文".repeat(1025)}\n---\n`,
    ),
    "skillDescription",
  );
});

test("escape-heavy base64 remains editable while invalid UTF-8 and NUL remain binary", () => {
  const high = "\u0001".repeat(4000);
  const input = {
    path: "control.txt",
    encoding: "base64",
    content: Buffer.from(high).toString("base64"),
  };
  assert.deepEqual(readSkillFile(input), text("control.txt", high));
  assert.deepEqual(packSkillFiles([readSkillFile(input)]), [input]);
  const utf8 = { path: "note.md", encoding: "utf8", content: "# A note\n文" };
  assert.deepEqual(packSkillFiles([readSkillFile(utf8)]), [utf8]);
  for (const inputBytes of [
    [0x61, 0],
    [0xc3, 0x28],
  ]) {
    const input = {
      path: "asset.bin",
      encoding: "base64",
      content: Buffer.from(inputBytes).toString("base64"),
    };
    assert.equal(readSkillFile(input).kind, "binary");
    assert.deepEqual(packSkillFiles([readSkillFile(input)]), [input]);
  }
});

test("the same slug is resolved personal over workspace over organization", () => {
  const shared = ["personal", "organization", "workspace"].map((scope) => ({
    id: scope,
    scope,
    slug: "review",
  }));
  const independent = {
    id: "independent",
    scope: "organization",
    slug: "reference",
  };
  const details = skillOverrides([...shared, independent]);
  assert.equal(details.get("organization").winner.id, "personal");
  assert.equal(details.get("workspace").winner.id, "personal");
  assert.deepEqual(
    details.get("personal").overridden.map(({ scope }) => scope),
    ["workspace", "organization"],
  );
  assert.equal(details.get(independent.id).winner.id, independent.id);
  assert.equal(
    skillOverrides(shared.slice(1)).get("organization").winner.id,
    "workspace",
  );
});

test("agent context dictionaries align on keys and interpolation slots", () => {
  const keys = (values) =>
    Object.keys(values)
      .filter(
        (key) =>
          key.startsWith("context.") ||
          ["nav.forAgents", "settings.agentContext"].includes(key),
      )
      .sort();
  assert.deepEqual(keys(en), keys(zh));
  const slots = (text) =>
    [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1]).sort();
  for (const key of keys(en)) {
    assert.ok(en[key].trim() && zh[key].trim());
    assert.deepEqual(slots(en[key]), slots(zh[key]), key);
  }
});

const instructionQuota = {
  items: [],
  total_chars: 0,
  max_items: 100,
  max_item_chars: 8000,
  max_total_chars: 32000,
};
const validInstruction = { title: "Title", body: "Body", enabled: true };

test("instruction limits count Unicode scalars and all saved bodies, even disabled", () => {
  assert.equal(
    instructionIssue(
      { ...validInstruction, title: "🦉".repeat(120), body: "𠮷".repeat(8000) },
      instructionQuota,
    ),
    undefined,
  );
  for (const title of ["🌒".repeat(121), "\u0085\u00a0", "\0a"])
    assert.equal(
      instructionIssue({ ...validInstruction, title }, instructionQuota),
      "title",
    );
  for (const body of ["🌒".repeat(8001), "\n\t\u3000", "\0a"])
    assert.equal(
      instructionIssue({ ...validInstruction, body }, instructionQuota),
      "body",
    );
  assert.equal(
    instructionIssue(
      { ...validInstruction, title: "\uFEFF" },
      instructionQuota,
    ),
    undefined,
  );
  const fullItems = Array.from({ length: 100 }, (_, i) => ({
    id: String(i),
    body: "🦉",
    enabled: false,
  }));
  assert.equal(
    instructionIssue(validInstruction, {
      ...instructionQuota,
      items: fullItems,
      total_chars: 100,
    }),
    "count",
  );
  assert.equal(
    instructionIssue(validInstruction, {
      ...instructionQuota,
      items: fullItems.slice(1),
      total_chars: 99,
    }),
    undefined,
  );
  assert.equal(
    instructionIssue(
      validInstruction,
      { ...instructionQuota, items: fullItems, total_chars: 100 },
      "1",
    ),
    undefined,
  );
  const fullBody = {
    ...instructionQuota,
    items: [{ id: "a", body: "🌒".repeat(8000), enabled: false }],
    total_chars: 32000,
  };
  assert.equal(instructionIssue(validInstruction, fullBody), "total");
  assert.equal(
    instructionIssue(validInstruction, { ...fullBody, total_chars: 31996 }),
    undefined,
  );
  assert.equal(instructionIssue(validInstruction, fullBody, "a"), undefined);
});

test("instruction XML mirrors server whitespace, escapes closing tags, and keeps namespace/order", () => {
  const org = {
    id: "o",
    scope: "organization",
    enabled: true,
    title: "A\"\t\r\n<&>'",
    body: ' x\t"\r\n\u000b]]>\n</instruction>',
  };
  const room = {
    ...org,
    id: "w",
    scope: "workspace",
    title: "W",
    body: "Workspace",
  };
  const user = {
    ...org,
    id: "p",
    scope: "personal",
    title: "P",
    body: "Personal",
  };
  const disabled = { ...room, id: "missing", enabled: false };
  const { xml, omitted } = renderInstructionXml([
    [org],
    [disabled, room],
    [user],
  ]);
  assert.equal(omitted, 0);
  assert.equal(
    xml,
    `<instructions>\n<instruction scope="organization" id="o" title="A&quot;&#9;&#13;&#10;&lt;&amp;&gt;'">\n x\t"&#13;\n�]]&gt;\n&lt;/instruction&gt;\n</instruction>\n<instruction scope="workspace" id="w" title="W">\nWorkspace\n</instruction>\n<instruction scope="personal" id="p" title="P">\nPersonal\n</instruction>\n</instructions>`,
  );
  assert.deepEqual(renderInstructionXml([[disabled], []]), {
    xml: "",
    omitted: 0,
  });
});

test("XML budget accounts for escaped UTF-8, skips whole oversized items and resets per layer", () => {
  const item = {
    id: "o",
    scope: "organization",
    enabled: true,
    title: "Safe",
    body: "🌒".repeat(7000),
  };
  const small = { ...item, id: "small", body: "<&範囲" };
  const room = { ...small, scope: "workspace", id: "room" };
  const { xml, omitted } = renderInstructionXml([[item, small], [room]]);
  assert.equal(omitted, 1);
  assert.doesNotMatch(xml, /id="o"/);
  assert.match(xml, /id="small"/);
  assert.match(xml, /id="room"/);
  assert.equal(renderInstructionXml([[item]], Infinity).omitted, 0);
  const bytes =
    Buffer.byteLength(renderInstructionXml([[small]]).xml) -
    Buffer.byteLength("<instructions>\n</instructions>");
  assert.equal(renderInstructionXml([[small]], bytes).omitted, 0);
  assert.equal(renderInstructionXml([[small]], bytes - 1).xml, "");
});

test("instruction moves use observed revisions, favor one PATCH and support ties and int32 limits", () => {
  const rows = (positions) =>
    positions.map((position, i) => ({
      id: String.fromCharCode(65 + i),
      revision: i + 5,
      position,
    }));
  assert.deepEqual(
    instructionMovePlan(rows([100, 200, 300]), {
      id: "C",
      neighbor: "B",
      direction: -1,
    }),
    [{ id: "C", revision: 7, position: 150 }],
  );
  assert.deepEqual(
    instructionMovePlan(rows([0, 1, 2]), {
      id: "B",
      neighbor: "C",
      direction: -1,
    }),
    [],
  );
  assert.equal(
    instructionMovePlan(rows([0, 1, 2]), {
      id: "A",
      neighbor: "absent",
      direction: 1,
    }),
    undefined,
  );
  for (const positions of [
    [0, 0, 0],
    [0, 1, 2],
    [-2147483648, -2147483647, -2147483646],
    [2147483645, 2147483646, 2147483647],
  ]) {
    for (const [move, order] of [
      [{ id: "B", neighbor: "A", direction: -1 }, "BAC"],
      [{ id: "B", neighbor: "C", direction: 1 }, "ACB"],
    ]) {
      const before = rows(positions);
      const patches = instructionMovePlan(before, move);
      for (const { id, revision, position } of patches) {
        assert.equal(revision, before.find((row) => row.id === id).revision);
        assert.equal(
          Number.isInteger(position) &&
            position >= -2147483648 &&
            position <= 2147483647,
          true,
        );
      }
      const after = before
        .map((row) => patches.find(({ id }) => id === row.id) ?? row)
        .sort((x, y) => x.position - y.position);
      assert.equal(after.map(({ id }) => id).join(""), order);
    }
  }
  const tied = rows([0, 0, 0, 0, 0]);
  const tiedMove = { id: "C", neighbor: "D", direction: 1 };
  const dir = (a, b) => a.position - b.position || a.id.localeCompare(b.id);
  const apply = (before, patches) =>
    before
      .map((row) => patches.find(({ id }) => row.id === id) ?? row)
      .sort(dir);
  const ids = (list) => list.map(({ id }) => id).join("");
  for (const [before, move, final] of [
    [tied, tiedMove, "ABDCE"],
    [
      rows([2, 1, 3, 0, 1, 1]).sort(dir),
      { id: "E", neighbor: "F", direction: 1 },
      "DBFEAC",
    ],
  ]) {
    const plan = instructionMovePlan(before, move);
    assert.equal(plan.at(-1).id, move.id);
    for (let done = 0; done <= plan.length; done++) {
      const partial = apply(before, plan.slice(0, done));
      assert.equal(
        ids(partial).replace(move.id, ""),
        ids(before).replace(move.id, ""),
      );
      assert.equal(
        ids(apply(partial, instructionMovePlan(partial, move))),
        final,
      );
    }
  }
  assert.equal(nextInstructionPosition(rows([0, 100])), 1124);
  assert.equal(nextInstructionPosition(rows([2147483647])), 2147483647);
});

test("instruction errors discriminate stale revisions and namespace limits", () => {
  assert.equal(instructionWriteFailure(409, "revision_conflict"), "revision");
  assert.equal(instructionWriteFailure(422, "instruction_full"), "quota");
  for (const [status, code] of [
    [409, "memory_exists"],
    [422, "revision_conflict"],
    [409, "instruction_full"],
    [404, undefined],
  ])
    assert.equal(instructionWriteFailure(status, code), undefined);
  assert.equal(typeof en["context.instructionQuotaFull"], "string");
  assert.equal(typeof zh["context.instructionQuotaFull"], "string");
});

const deleteTarget = {
  id: "a",
  title: "Original instruction",
  body: "Original body",
  enabled: true,
  revision: 3,
  position: 10,
  scope: "workspace",
  updated_at: "2026-12-14T12:00:00Z",
};
const deleteConflict = { kind: "delete", item: deleteTarget };

test("canceling delete conflict retains the exact draft and observed revision", () => {
  const draft = {
    fields: { title: "Draft title", body: "My unsaved body", enabled: false },
    base: deleteTarget,
  };
  const state = { draft, conflict: deleteConflict };
  assert.equal(instructionEditingLocked(state.conflict, false), true);
  const canceled = cancelInstructionConflict(state);
  assert.equal(canceled.conflict, null);
  assert.strictEqual(canceled.draft, draft);
  assert.equal(canceled.draft.base.revision, 3);
  assert.equal(instructionEditingLocked(canceled.conflict, false), false);
});

test("every non-save instruction conflict locks editing until it is canceled", () => {
  for (const conflict of [
    deleteConflict,
    { kind: "toggle", item: deleteTarget, enabled: false },
    { kind: "move", move: { id: "a", neighbor: "b", direction: 1 } },
  ]) {
    const state = { draft: null, conflict };
    assert.equal(instructionEditingLocked(conflict, false), true);
    assert.equal(cancelInstructionConflict(state).conflict, null);
  }
  const save = { draft: null, conflict: { kind: "save" } };
  assert.equal(instructionEditingLocked(save.conflict, false), false);
  assert.strictEqual(cancelInstructionConflict(save), save);
  assert.equal(instructionEditingLocked(null, true), true);
});

test("delete recovery selects the intended item even if refetch reorders, renames or removes it", () => {
  const other = { ...deleteTarget, id: "b", position: 0, title: "Now first" };
  const latest = { ...deleteTarget, title: "Renamed remotely", revision: 4 };
  const state = { draft: null, conflict: deleteConflict };
  assert.strictEqual(selectedInstruction([other, latest], null, state), latest);
  assert.strictEqual(
    selectedInstruction([other, latest], other.id, state),
    latest,
  );
  assert.strictEqual(selectedInstruction([other], null, state), deleteTarget);
  assert.strictEqual(selectedInstruction([], null, state), deleteTarget);
  assert.equal(state.conflict.item.title, "Original instruction");
  assert.equal(state.conflict.item.id, "a");
});
