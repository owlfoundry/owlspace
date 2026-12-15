import { Component, useSyncExternalStore, type ReactNode } from "react";
import { useLocale } from "../i18n/provider";
import { createChunkRecovery } from "../recovery";
import { Button } from "./ui/Button";

const recovery = createChunkRecovery(window);
recovery.listen();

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
