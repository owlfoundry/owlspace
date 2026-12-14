import type { Schema } from "./session";

export function providerBrand({
  kind,
  brand,
}: Schema<"OwlAuthPublicProvider">):
  "github" | "google" | "feishu" | "lark" | "sso" {
  switch (brand?.toLowerCase()) {
    case "github":
      return "github";
    case "google":
      return "google";
    case "feishu":
      return "feishu";
    case "lark":
      return "lark";
  }
  return kind === "oidc" ? "sso" : kind;
}

export function owlAuthChoices(config?: Schema<"OwlAuthPublicConfig">) {
  const providers = (config?.providers ?? []).map((provider) => ({
    type: "provider" as const,
    key: provider.key,
    brand: providerBrand(provider),
    name: provider.display_name,
  }));
  const hasEmail = !!config?.email_proof_modes.length;
  return {
    providers,
    hasEmail,
    useHostedFallback: !providers.length && !hasEmail,
  };
}

export function owlAuthLoginBody(
  returnTo: URL | null,
  providerKey: string | undefined,
  uiLocale: string,
): Schema<"OwlAuthLoginRequest"> {
  return {
    return_to: returnTo ? returnTo.pathname + returnTo.search : null,
    ...(providerKey ? { provider_key: providerKey } : {}),
    ui_locale: uiLocale,
  };
}
