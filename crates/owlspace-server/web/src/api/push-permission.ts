import { ValidationError } from "../i18n/validation-error.ts";

export async function requestPushPermission() {
  if (typeof Notification === "undefined") return;
  const permission =
    Notification.permission === "default"
      ? await Notification.requestPermission().catch(() => "denied" as const)
      : Notification.permission;
  if (permission !== "granted")
    throw new ValidationError("validation.pushPermission");
}
