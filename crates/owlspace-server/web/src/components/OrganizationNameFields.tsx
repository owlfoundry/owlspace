import { useState } from "react";
import { useLocale } from "../i18n/provider";
import { Field, Input } from "./ui";
import { field } from "./ui/action";

export function organizationNames(data: FormData) {
  const organization_name = field(data, "organization_name").trim();
  const workspace_name = field(data, "workspace_name").trim();
  return {
    ...(organization_name && { organization_name }),
    ...(workspace_name && { workspace_name }),
  };
}

export function OrganizationNameFields({
  initialName = "",
  fallbackName,
  autoFocus,
  disabled,
}: {
  initialName?: string | undefined;
  fallbackName?: string | undefined;
  autoFocus?: boolean;
  disabled?: boolean;
}) {
  const { t } = useLocale();
  const [name, setName] = useState(initialName);
  return (
    <>
      <Field label={t("workspace.organizationName")}>
        <Input
          name="organization_name"
          value={name}
          onChange={(event) => setName(event.currentTarget.value)}
          placeholder={fallbackName}
          required={!fallbackName}
          pattern={fallbackName ? undefined : ".*\\S.*"}
          autoFocus={autoFocus}
          disabled={disabled}
          controlSize="full"
        />
      </Field>
      <Field
        label={t("workspace.initialNameOptional")}
        hint={t("workspace.initialNameHint")}
      >
        <Input
          name="workspace_name"
          disabled={disabled}
          controlSize="full"
          placeholder={name.trim() || fallbackName}
        />
      </Field>
    </>
  );
}
