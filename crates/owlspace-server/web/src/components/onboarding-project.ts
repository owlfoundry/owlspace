import type { Schema } from "../api/session";

export type Directory = Schema<"ProjectDirectory">;
export type Project = Schema<"WorkspaceProject">;
export type ProjectChoice = Pick<Project, "project_id" | "name">;
export type Inventory = Schema<"MachineProjectDirectories">;

export function directoryParent(path: string) {
  return (
    path
      .replace(/[\\/]+$/, "")
      .split(/[\\/]/)
      .at(-2) || ""
  );
}

export function projectForDirectory(
  directory: Directory,
  projects: readonly Project[],
  inventory: Inventory,
) {
  const options: { project: Project; root: Project["roots"][number] }[] = [];
  for (const project of projects) {
    const status = inventory.projects.find(
      (entry) => entry.project_id === project.project_id,
    );
    const roots = status?.roots ?? [];
    const available = roots.filter(
      ({ resolution }) =>
        resolution.status === "mapped" || resolution.status === "matched",
    );
    if (
      available.length === project.roots.length &&
      available.some(
        ({ resolution }) =>
          "path" in resolution && resolution.path === directory.path,
      )
    ) {
      return { matched: project, options: [] };
    }
    for (const root of project.roots) {
      if (
        root.match_name === directory.name ||
        (project.name === directory.name.trim() &&
          root.root_id === project.primary_root_id)
      ) {
        options.push({ project, root });
      }
    }
  }
  return { options };
}

export function matchedProjects(
  projects: readonly Project[],
  inventory: Inventory | undefined,
) {
  return projects.filter((project) => {
    const status = inventory?.projects.find(
      (entry) => entry.project_id === project.project_id,
    );
    return (
      status?.roots.length === project.roots.length &&
      status.roots.every(
        ({ resolution }) =>
          resolution.status === "mapped" || resolution.status === "matched",
      )
    );
  });
}

export function singleRootProject(
  machine: string,
  directory: Directory,
): Schema<"CreateWorkspaceProject"> {
  return {
    name: directory.name.trim(),
    machine_id: machine,
    roots: [{ path: directory.path, primary: true }],
  };
}

export function soleDefaultCandidate(
  projects: Schema<"WorkspaceProjects"> | undefined,
) {
  return projects &&
    !projects.default_project_id &&
    projects.projects.length === 1
    ? projects.projects[0]
    : undefined;
}

export function inheritedProject(
  selection: string | null | undefined,
  board: string | null | undefined,
  workspace: string | null | undefined,
) {
  if (selection !== null) return null;
  if (board) return { source: "board", id: board } as const;
  if (workspace) return { source: "workspace", id: workspace } as const;
  return null;
}

export async function setProjectIfUnset(
  channel: { revision: number; project_id?: string | null },
  project: string,
  write: (_body: {
    action: "set_project";
    expected_revision: number;
    project_id: string;
  }) => Promise<unknown>,
) {
  if (!channel.project_id)
    await write({
      action: "set_project",
      expected_revision: channel.revision,
      project_id: project,
    });
}
