import { useLocale } from "../../i18n/provider";
import type { ComponentPropsWithRef, ReactNode } from "react";
import { Button } from "./Button";
import { Textarea } from "./Field";
import { Icon } from "./Icon";
import { Combobox, type Choice } from "./Select";

export function Composer({
  variant = "form",
  label,
  textarea,
  tools,
  formatting,
  mentionPopup,
  attachments,
  children,
  submit,
  submitDisabled,
  busy,
  onSubmit,
}: {
  variant?: "form" | "chat";
  label: string;
  textarea: ComponentPropsWithRef<"textarea">;
  tools?: ReactNode;
  formatting?: ReactNode;
  mentionPopup?: ReactNode;
  attachments?: ReactNode;
  children?: ReactNode;
  submit: string;
  submitDisabled?: boolean;
  busy?: boolean;
  onSubmit: () => void;
}) {
  return (
    <form
      className="composer-form"
      onSubmit={(event) => {
        event.preventDefault();
        onSubmit();
      }}
    >
      <div className={`composer composer--${variant}`}>
        {mentionPopup}
        {variant === "chat" ? (
          <>
            {formatting}
            <Textarea
              className="composer-chat-input"
              aria-label={label}
              rows={1}
              {...textarea}
            />
            {attachments && (
              <div className="composer-attachments">{attachments}</div>
            )}
            <div className="composer-chat-bar">
              {tools}
              <Button
                type="submit"
                variant="primary"
                className="discussion-editor-button composer-send"
                icon={<Icon name="send" />}
                aria-label={submit}
                title={submit}
                pending={busy ?? false}
                disabled={submitDisabled ?? false}
              />
            </div>
          </>
        ) : (
          <>
            <Textarea aria-label={label} rows={3} {...textarea} />
            {attachments && (
              <div className="composer-attachments">{attachments}</div>
            )}
            <div className="composer-footer">
              <div className="composer-tools">{tools}</div>
              <Button
                type="submit"
                variant="primary"
                size="sm"
                pending={busy ?? false}
                disabled={submitDisabled ?? false}
              >
                {submit}
              </Button>
            </div>
          </>
        )}
      </div>
      {children}
    </form>
  );
}

export function MentionPicker({
  options,
  disabled,
  choose,
}: {
  options: readonly Choice[];
  disabled?: boolean;
  choose: (_value: string) => void;
}) {
  const { t } = useLocale();
  return options.length ? (
    <Combobox
      aria-label={t("composer.mentionSomeone")}
      value=""
      placeholder={t("composer.mention")}
      className="composer-mention"
      icon={<Icon name="mention" />}
      options={options}
      disabled={disabled}
      onValueChange={choose}
    />
  ) : (
    <Button
      variant="quiet"
      className="composer-mention"
      icon={<Icon name="mention" />}
      aria-label={t("composer.mentionSomeone")}
      title={t("composer.noMentionTargets")}
      disabled
    />
  );
}
