import { CORE_SCHEMA, load } from "js-yaml";
import { scalarCount, skillLimits } from "./agent-context-model.ts";

export function skillFrontmatterIssue(markdown: string) {
  const lines = markdown.split("\n").map((line) => line.replace(/\r+$/, ""));
  const end = lines.indexOf("---", 1);
  if (lines[0] !== "---" || end < 2) return "skillFrontmatter";
  let meta: unknown;
  try {
    meta = load(lines.slice(1, end).join("\n"), { schema: CORE_SCHEMA });
  } catch {
    return "skillFrontmatter";
  }
  if (typeof meta !== "object" || meta === null) return "skillFrontmatter";
  const { name, description } = meta as Record<string, unknown>;
  if (
    typeof name !== "string" ||
    name.length > skillLimits.slug ||
    !/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(name)
  )
    return "skillSlug";
  if (
    typeof description !== "string" ||
    !description.trim() ||
    description.includes("\0") ||
    scalarCount(description) > skillLimits.description
  )
    return "skillDescription";
  return undefined;
}

export const skillTemplate = (description: string) =>
  `---\nname: my-skill\ndescription: ${JSON.stringify(description)}\n---\n\n`;
