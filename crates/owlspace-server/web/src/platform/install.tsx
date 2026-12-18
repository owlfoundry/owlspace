import {
  createContext,
  useContext,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { Button, SettingRow, SettingsCard } from "../components/ui";
import { useLocale } from "../i18n/provider";
import { captureInstall, type InstallStatus } from "./install-state";
import { isAppleMobile, isMacDesktop } from "./platform";
import { useStandalone } from "./window-mode";

const InstallContext = createContext<{
  status: InstallStatus;
  install: () => Promise<void>;
}>({ status: "manual", install: async () => {} });

export function InstallProvider({
  controller,
  children,
}: {
  controller: ReturnType<typeof captureInstall>;
  children: ReactNode;
}) {
  const status = useSyncExternalStore(
    controller.subscribe,
    controller.snapshot,
    (): InstallStatus => "manual",
  );
  return (
    <InstallContext value={{ status, install: controller.install }}>
      {children}
    </InstallContext>
  );
}

export function InstallSettings() {
  const { t } = useLocale();
  const standalone = useStandalone();
  const { status, install } = useContext(InstallContext);
  const manual = t(
    isAppleMobile()
      ? "install.appleMobile"
      : isMacDesktop() &&
          /Safari\//i.test(navigator.userAgent) &&
          !/Chrome\/|Chromium\/|Edg\/|Firefox\//i.test(navigator.userAgent)
        ? "install.safariMac"
        : "install.browser",
  );
  const detail = standalone
    ? t("install.running")
    : status === "installed"
      ? t("install.installed")
      : !window.isSecureContext
        ? t("install.secure")
        : status === "manual"
          ? manual
          : undefined;
  return (
    <SettingsCard title={t("install.title")} detail={detail}>
      {detail === undefined && (
        <>
          <SettingRow label={t("install.device")}>
            <Button
              disabled={status === "prompting"}
              onClick={() => void install()}
            >
              {t("install.action")}
            </Button>
          </SettingRow>
          <details className="install-instructions">
            <summary>{t("install.manual")}</summary>
            <p>{manual}</p>
          </details>
        </>
      )}
    </SettingsCard>
  );
}
