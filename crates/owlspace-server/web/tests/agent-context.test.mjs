import assert from "node:assert/strict";
import { test } from "node:test";
import { Buffer } from "node:buffer";
import { URL, URLSearchParams } from "node:url";
import {
  agentContextAuthority,
  contextBase,
  contextQueryKey,
  contextRoutes,
  contextTab,
  instructionLimit,
  instructionRoutes,
  isMemorySaveConflict,
  markDraftConflict,
  memoryIssue,
  memoryLimits,
  memoryWriteBody,
  packSkillFiles,
  readSkillFile,
  relativePath,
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
  assert.equal(instructionLimit("organization"), 32_000);
  assert.equal(instructionLimit("organization"), 32_000);
  assert.equal(instructionLimit("workspace"), 32_000);
  assert.equal(instructionLimit("personal"), 32_000);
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
