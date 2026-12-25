import type { Schema } from "./session";

// sessionStorage already scopes this public config to the current tab and origin.
const storageKey = "owlspace.owlauth.config";
const cacheTtlMs = 10 * 60_000;

type Config = Schema<"OwlAuthPublicConfig">;
type Provider = Schema<"OwlAuthPublicProvider">;

function isProvider(value: unknown): value is Provider {
  if (!value || typeof value !== "object") return false;
  const { key, display_name, kind, brand } = value as Record<string, unknown>;
  return (
    typeof key === "string" &&
    // Match the Browser API's provider_key validation (auth/http.rs).
    key.length >= 1 &&
    key.length <= 64 &&
    !/[^A-Za-z0-9._-]/.test(key) &&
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

function freshConfig(stored: string): Config | undefined {
  try {
    const entry: unknown = JSON.parse(stored);
    if (!entry || typeof entry !== "object") return;
    const { cachedAt, config } = entry as Record<string, unknown>;
    if (typeof cachedAt !== "number" || !Number.isSafeInteger(cachedAt)) return;
    const age = Date.now() - cachedAt;
    if (age < 0 || age >= cacheTtlMs) return;
    return publicConfig(config);
  } catch {
    return undefined;
  }
}

export function readOwlAuthConfig(): Config | undefined {
  try {
    const stored = sessionStorage.getItem(storageKey);
    if (stored === null) return;
    const config = freshConfig(stored);
    if (config) return config;
    sessionStorage.removeItem(storageKey);
  } catch {
    // Login discovery still works when session storage is unavailable.
  }
}

export function cacheOwlAuthConfig(config: Config) {
  const data = publicConfig(config);
  try {
    if (data) {
      sessionStorage.setItem(
        storageKey,
        JSON.stringify({ cachedAt: Date.now(), config: data }),
      );
    } else {
      sessionStorage.removeItem(storageKey);
    }
  } catch {
    // Login discovery still works when session storage is unavailable.
  }
}
