import { appUrl, type Schema } from "../../api/session";
import { useLocale, type Key } from "../../i18n/provider";

export const providers = {
  a13n_service: {
    label: "provider.a13n",
    icon: "agent-foundation.svg",
    mono: false,
  },
  anthropic_managed: {
    label: "provider.anthropic",
    icon: "anthropic.svg",
    mono: true,
  },
  openai_agents: { label: "provider.openai", icon: "openai.svg", mono: true },
} as const satisfies Record<
  Schema<"CloudProviderKind">,
  { label: Key; icon: string; mono: boolean }
>;
export const kinds = Object.keys(providers) as (keyof typeof providers)[];

export function ProviderIcon({ kind }: { kind: keyof typeof providers }) {
  const provider = providers[kind];
  return (
    <img
      className="provider-icon"
      src={appUrl(`runtimes/${provider.icon}`)}
      data-mono={provider.mono || undefined}
      alt=""
      width="25"
      height="25"
    />
  );
}

export function ProviderLabel({ kind }: { kind: keyof typeof providers }) {
  const { t } = useLocale();
  return <>{t(providers[kind].label)}</>;
}
