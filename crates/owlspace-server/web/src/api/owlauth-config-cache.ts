import type { Schema } from "./session";

// sessionStorage already scopes this public config to the current tab and origin.
const storageKey = "owlspace.owlauth.config";

type Config = Schema<"OwlAuthPublicConfig">;
type Provider = Schema<"OwlAuthPublicProvider">;

function isProvider(value: unknown): value is Provider {
  if (!value || typeof value !== "object") return false;
  const { key, display_name, kind, brand } = value as Record<string, unknown>;
  return (
    typeof key === "string" &&
    key.length > 0 &&
    typeof display_name === "string" &&
    display_name.length > 0 &&
    (kind === "github" || kind === "feishu" || kind === "oidc") &&
    (brand == null || typeof brand === "string")
  );
}

function publicConfig(value: unknown): Config | undefined {
  if (!value || typeof value !== "object") return;
  const { providers, email_proof_modes } = value as Record<string, unknown>;
  if (
    !Array.isArray(providers) ||
    !providers.every(isProvider) ||
    !Array.isArray(email_proof_modes) ||
    !email_proof_modes.every((mode) => mode === "otp" || mode === "magic_link")
  )
    return;
  return {
    providers: providers.map(({ key, display_name, kind, brand }) => ({
      key,
      display_name,
      kind,
      ...(brand !== undefined && { brand }),
    })),
    email_proof_modes,
  };
}

export function readOwlAuthConfig(): Config | undefined {
  try {
    return publicConfig(
      JSON.parse(sessionStorage.getItem(storageKey) ?? "null"),
    );
  } catch {
    return undefined;
  }
}

export function cacheOwlAuthConfig(config: Config) {
  const data = publicConfig(config);
  if (!data) return;
  try {
    sessionStorage.setItem(storageKey, JSON.stringify(data));
  } catch {
    // Login discovery still works when session storage is unavailable.
  }
}
