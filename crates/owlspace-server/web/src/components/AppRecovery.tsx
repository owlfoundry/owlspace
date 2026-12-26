import { Component, useSyncExternalStore, type ReactNode } from "react";
import type { Locale } from "../i18n/locale";
import { useLocale } from "../i18n/provider";
import { createChunkRecovery } from "../recovery";
import { Button } from "./ui/Button";

const recovery = createChunkRecovery(window);
recovery.listen();

const bootstrapCopy: Record<
  Locale,
  { title: string; detail: string; reload: string }
> = {
  en: {
    title: "OwlSpace could not load this page",
    detail:
      "Check your network connection and reload to get the current version of OwlSpace.",
    reload: "Reload OwlSpace",
  },
  zh: {
    title: "无法加载此页面",
    detail: "请检查网络连接并重新加载，以获取最新版 OwlSpace。",
    reload: "重新加载 OwlSpace",
  },
};

export function BootstrapRecovery({
  locale,
  onReload = () => window.location.reload(),
}: {
  locale: Locale;
  onReload?: (() => void) | undefined;
}) {
  const copy = bootstrapCopy[locale] ?? bootstrapCopy.en;
  return (
    <main className="entry" aria-labelledby="recovery-title">
      <div className="entry-center">
        <section className="entry-card" role="alert">
          <h1 id="recovery-title">{copy.title}</h1>
          <p className="muted">{copy.detail}</p>
          <Button type="button" variant="primary" onClick={onReload}>
            {copy.reload}
          </Button>
        </section>
      </div>
    </main>
  );
}

export async function resolveBootstrapElement({
  locale,
  loadCatalog,
  children,
  onReload,
}: {
  locale: Locale;
  loadCatalog: (_locale: Locale) => Promise<unknown>;
  children: ReactNode;
  onReload?: (() => void) | undefined;
}): Promise<ReactNode> {
  try {
    await loadCatalog(locale);
    return children;
  } catch {
    return <BootstrapRecovery locale={locale} onReload={onReload} />;
  }
}

function Reload() {
  const { t } = useLocale();
  return (
    <Button type="button" onClick={() => window.location.reload()}>
      {t("recovery.reload")}
    </Button>
  );
}

export function AppRecovery() {
  const { t } = useLocale();
  return (
    <main className="entry" aria-labelledby="recovery-title">
      <section className="entry-card">
        <h1 id="recovery-title">{t("recovery.title")}</h1>
        <p>{t("recovery.detail")}</p>
        <Reload />
      </section>
    </main>
  );
}

export function PreloadNotice() {
  const { t } = useLocale();
  const failed = useSyncExternalStore(recovery.subscribe, recovery.snapshot);
  if (!failed) return null;
  return (
    <aside className="notice row spread" role="alert">
      <span>{t("recovery.preload")}</span>
      <Reload />
    </aside>
  );
}

export class AppErrorBoundary extends Component<
  { children: ReactNode },
  { failed: boolean }
> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  render() {
    return this.state.failed ? <AppRecovery /> : this.props.children;
  }
}
