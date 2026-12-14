import { ValidationError } from "../i18n/validation-error.ts";
import type { Schema } from "./session";

export const cloudOrg = "/api/browser/organizations/{org}/cloud";
export const cloudWork =
  "/api/browser/organizations/{org}/workspaces/{workspace}/cloud";
export const machineCredential =
  "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/credential";
export const attachMachine =
  "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}";

export function cloudBaseUrl(value: string) {
  if (!/^https?:\/\//i.test(value)) return null;
  try {
    const url = new URL(value);
    if (!url.hostname || url.username || url.password || url.hash || url.search)
      return null;
    return url.href.replace(/\/$/, "");
  } catch {
    return null;
  }
}

export function cloudWebhookSecret(value: string) {
  const suffix = value.startsWith("whsec_") ? value.slice(6) : "";
  if (
    !/^[A-Za-z0-9+/]{32,128}={0,2}$/.test(suffix) ||
    suffix.length > 128 ||
    suffix.length % 4 !== 0
  )
    return false;
  try {
    return btoa(atob(suffix)) === suffix && atob(suffix).length >= 24;
  } catch {
    return false;
  }
}

export function connectionUpdate(
  current: Schema<"CloudConnection">,
  form: { name: string; baseUrl: string; scope: string; key: string },
): Schema<"CloudConnectionUpdate"> {
  const update: Schema<"CloudConnectionUpdate"> = {};
  if (form.name !== current.name) update.name = form.name;
  if (current.provider_kind === "a13n_service") {
    const address = cloudBaseUrl(form.baseUrl);
    if (!address) throw new ValidationError("validation.cloudUrl");
    if (address !== cloudBaseUrl(current.base_url)) update.base_url = address;
  }
  if (
    current.provider_kind !== "openai_agents" &&
    (form.scope || null) !== (current.external_scope_id ?? null)
  )
    update.external_scope_id = form.scope || null;
  if (
    (update.base_url !== undefined || update.external_scope_id !== undefined) &&
    !form.key
  )
    throw new ValidationError("validation.cloudNewKey");
  if (form.key) update.api_key = form.key;
  return update;
}

export function a13nEnvironment(
  mode: Schema<"A13nEnvironmentSelection">["mode"],
  id: string,
): Schema<"A13nEnvironmentSelection"> {
  switch (mode) {
    case "thread_instance":
      return { mode, environment_id: id };
    case "run_existing":
      return { mode, environment_id: id };
    case "run_fresh":
      return { mode, template_id: id };
    case "agent_default":
      return { mode };
    case "run_none":
      return { mode };
  }
}

export function bindingRequest(
  binding: Schema<"CloudAgentBinding">,
  catalog: Schema<"CloudProviderCatalog">,
  autoApprove: boolean,
): Schema<"CloudBindingPut"> | null {
  const includes = (items: readonly { id: string }[], id: string) =>
    items.some((item) => item.id === id);
  if (!includes(catalog.agents, binding.remote_agent_id)) return null;
  switch (binding.provider_kind) {
    case "a13n_service": {
      if (catalog.provider_kind !== binding.provider_kind) return null;
      const env = binding.environment;
      if (
        (env.mode === "run_fresh" &&
          !includes(catalog.environment_templates, env.template_id)) ||
        ((env.mode === "thread_instance" || env.mode === "run_existing") &&
          !includes(catalog.environments, env.environment_id))
      )
        return null;
      break;
    }
    case "anthropic_managed":
      if (
        catalog.provider_kind !== binding.provider_kind ||
        !includes(catalog.environments, binding.environment_id)
      )
        return null;
      break;
    case "openai_agents":
      if (catalog.provider_kind !== binding.provider_kind) return null;
      if (
        binding.environment?.type === "template" &&
        !includes(
          catalog.environment_templates,
          binding.environment.environment_template_id,
        )
      )
        return null;
      if (
        binding.environment?.type === "self_hosted" &&
        !binding.environment.workspace_directory.trim()
      )
        return null;
      break;
  }
  return { binding, auto_approve: autoApprove };
}
