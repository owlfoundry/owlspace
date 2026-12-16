import { queryOptions } from "@tanstack/react-query";
import { ValidationError } from "../i18n/validation-error";
import { api, ApiError, required, type Schema } from "./session";
import {
  contextBase,
  contextQueryKey,
  contextRoutes,
  instructionItemRoutes,
  instructionRoutes,
  instructionWriteFailure,
  isMemorySaveConflict,
  type ContextTarget,
  type MemoryWrite,
} from "./agent-context-model";

export type ContextProof = () => { "x-owlspace-csrf": string };

export class ContextError extends ApiError {}
function check(result: {
  response: Response;
  error?: { code: string } | undefined;
}) {
  if (!result.response.ok)
    throw new ContextError(result.response.status, result.error?.code);
}
function result<T>(response: {
  response: Response;
  data?: T | undefined;
  error?: { code: string } | undefined;
}): T {
  check(response);
  if (response.data === undefined)
    throw new ValidationError("validation.emptyResponse");
  return response.data;
}

const spacePath = ({ org, workspace }: ContextTarget) => ({ org, workspace });

export const instructionsQuery = (target: ContextTarget) =>
  queryOptions({
    meta: { clearOnAccessLoss: true },
    queryKey: contextQueryKey(target, "instructions"),
    queryFn: async ({ signal }) => {
      const { org, layer } = target;
      return required(
        layer === "workspace"
          ? await api.GET(instructionRoutes.workspace, {
              params: { path: spacePath(target) },
              signal,
            })
          : await api.GET(instructionRoutes[layer], {
              params: { path: { org } },
              signal,
            }),
      );
    },
  });
export async function createInstruction(
  target: ContextTarget,
  body: Schema<"CreateInstructionItem">,
  proof: ContextProof,
) {
  const { org, layer } = target;
  const headers = proof();
  return result(
    layer === "workspace"
      ? await api.POST(instructionRoutes.workspace, {
          headers,
          params: { path: spacePath(target) },
          body,
        })
      : await api.POST(instructionRoutes[layer], {
          headers,
          params: { path: { org } },
          body,
        }),
  );
}

export async function updateInstruction(
  target: ContextTarget,
  item: string,
  body: Schema<"UpdateInstructionItem">,
  proof: ContextProof,
) {
  const { org, layer } = target;
  const headers = proof();
  return result(
    layer === "workspace"
      ? await api.PATCH(instructionItemRoutes.workspace, {
          headers,
          params: { path: { ...spacePath(target), item } },
          body,
        })
      : await api.PATCH(instructionItemRoutes[layer], {
          headers,
          params: { path: { org, item } },
          body,
        }),
  );
}

export async function deleteInstruction(
  target: ContextTarget,
  item: string,
  expected_revision: number,
  proof: ContextProof,
) {
  const { org, layer } = target;
  const headers = proof();
  const query = { expected_revision };
  check(
    layer === "workspace"
      ? await api.DELETE(instructionItemRoutes.workspace, {
          headers,
          params: { path: { ...spacePath(target), item }, query },
        })
      : await api.DELETE(instructionItemRoutes[layer], {
          headers,
          params: { path: { org, item }, query },
        }),
  );
}

export const instructionFailure = (error: unknown) =>
  error instanceof ContextError
    ? instructionWriteFailure(error.status, error.code)
    : undefined;

export const memoriesQuery = (target: ContextTarget) =>
  queryOptions({
    meta: { clearOnAccessLoss: true },
    queryKey: contextQueryKey(target, "memory"),
    queryFn: async ({ signal }) => {
      const scope = target.layer;
      return required(
        contextBase(scope) === "workspace"
          ? await api.GET(contextRoutes.workspace.memories, {
              params: { path: { ...spacePath(target), scope } },
              signal,
            })
          : await api.GET(contextRoutes.organization.memories, {
              params: { path: { org: target.org, scope } },
              signal,
            }),
      ).items;
    },
  });
export function memoryQuery(target: ContextTarget, path: string) {
  return queryOptions({
    meta: { clearOnAccessLoss: true },
    queryKey: contextQueryKey(target, "memory", path),
    queryFn: async ({ signal }) => fetchMemory(target, path, signal),
  });
}
export async function fetchMemory(
  target: ContextTarget,
  path: string,
  signal?: AbortSignal,
) {
  const scope = target.layer;
  const query = { path };
  return result(
    contextBase(scope) === "workspace"
      ? await api.GET(contextRoutes.workspace.memory, {
          params: { path: { ...spacePath(target), scope }, query },
          ...(signal && { signal }),
        })
      : await api.GET(contextRoutes.organization.memory, {
          params: { path: { org: target.org, scope }, query },
          ...(signal && { signal }),
        }),
  );
}
export async function saveMemory(
  target: ContextTarget,
  body: MemoryWrite,
  proof: ContextProof,
) {
  const scope = target.layer;
  return result(
    contextBase(scope) === "workspace"
      ? await api.PUT(contextRoutes.workspace.memory, {
          headers: proof(),
          params: { path: { ...spacePath(target), scope } },
          body,
        })
      : await api.PUT(contextRoutes.organization.memory, {
          headers: proof(),
          params: { path: { org: target.org, scope } },
          body,
        }),
  );
}
export async function deleteMemory(
  target: ContextTarget,
  path: string,
  fence: { file_id: string; revision: number },
  proof: ContextProof,
) {
  const scope = target.layer;
  const query = {
    path,
    expected_revision: fence.revision,
    expected_file_id: fence.file_id,
  };
  check(
    contextBase(scope) === "workspace"
      ? await api.DELETE(contextRoutes.workspace.memory, {
          headers: proof(),
          params: { path: { ...spacePath(target), scope }, query },
        })
      : await api.DELETE(contextRoutes.organization.memory, {
          headers: proof(),
          params: { path: { org: target.org, scope }, query },
        }),
  );
}

export const skillsQuery = (target: ContextTarget) =>
  queryOptions({
    meta: { clearOnAccessLoss: true },
    queryKey: contextQueryKey(target, "skills"),
    queryFn: async ({ signal }) => {
      const query = { scope: target.layer };
      return required(
        contextBase(target.layer) === "workspace"
          ? await api.GET(contextRoutes.workspace.skills, {
              params: { path: spacePath(target), query },
              signal,
            })
          : await api.GET(contextRoutes.organization.skills, {
              params: { path: { org: target.org }, query },
              signal,
            }),
      ).items;
    },
  });
export const skillQuery = (target: ContextTarget, skill: string) =>
  queryOptions({
    meta: { clearOnAccessLoss: true },
    queryKey: contextQueryKey(target, "skills", skill),
    queryFn: async ({ signal }) => fetchSkill(target, skill, signal),
  });
export async function fetchSkill(
  target: ContextTarget,
  skill: string,
  signal?: AbortSignal,
) {
  return result(
    contextBase(target.layer) === "workspace"
      ? await api.GET(contextRoutes.workspace.skill, {
          params: { path: { ...spacePath(target), skill } },
          ...(signal && { signal }),
        })
      : await api.GET(contextRoutes.organization.skill, {
          params: { path: { org: target.org, skill } },
          ...(signal && { signal }),
        }),
  );
}
export async function createSkill(
  target: ContextTarget,
  files: Schema<"SkillFileInput">[],
  proof: ContextProof,
) {
  const body = { scope: target.layer, files };
  return result(
    contextBase(target.layer) === "workspace"
      ? await api.POST(contextRoutes.workspace.skills, {
          headers: proof(),
          params: { path: spacePath(target) },
          body,
        })
      : await api.POST(contextRoutes.organization.skills, {
          headers: proof(),
          params: { path: { org: target.org } },
          body,
        }),
  );
}
export async function updateSkill(
  target: ContextTarget,
  skill: string,
  expected_revision: number,
  files: Schema<"SkillFileInput">[],
  proof: ContextProof,
) {
  const body = { expected_revision, files };
  return result(
    contextBase(target.layer) === "workspace"
      ? await api.PUT(contextRoutes.workspace.skill, {
          headers: proof(),
          params: { path: { ...spacePath(target), skill } },
          body,
        })
      : await api.PUT(contextRoutes.organization.skill, {
          headers: proof(),
          params: { path: { org: target.org, skill } },
          body,
        }),
  );
}
export async function deleteSkill(
  target: ContextTarget,
  skill: string,
  expected_revision: number,
  proof: ContextProof,
) {
  const query = { expected_revision };
  check(
    contextBase(target.layer) === "workspace"
      ? await api.DELETE(contextRoutes.workspace.skill, {
          headers: proof(),
          params: { path: { ...spacePath(target), skill }, query },
        })
      : await api.DELETE(contextRoutes.organization.skill, {
          headers: proof(),
          params: { path: { org: target.org, skill }, query },
        }),
  );
}
export const revisionConflict = (error: unknown) =>
  error instanceof ContextError &&
  error.status === 409 &&
  error.code === "revision_conflict";

export const memorySaveConflict = (error: unknown) =>
  error instanceof ContextError &&
  isMemorySaveConflict(error.status, error.code);
