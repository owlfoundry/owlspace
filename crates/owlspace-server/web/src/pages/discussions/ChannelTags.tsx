import { useState } from "react";
import { tagSearchKey, type TagChoice } from "../../api/channel-tags";
import { Button, Field, Input } from "../../components/ui";
import { useLocale } from "../../i18n/provider";

export function TagField({
  tags,
  setTags,
  suggestions,
  disabled,
}: {
  tags: string[];
  setTags: (_tags: string[]) => void;
  suggestions: TagChoice[];
  disabled?: boolean;
}) {
  const { t } = useLocale();
  const [text, setText] = useState("");
  const current = text.trim().normalize("NFC");
  const full = tags.length >= 5;
  const canAdd =
    !!current && [...current].length <= 32 && !/\p{Cc}/u.test(text);
  const hasTag = (name: string) =>
    tags.some((tag) => tagSearchKey(tag) === tagSearchKey(name));
  const visible = suggestions
    .filter(
      ({ name, key }) =>
        !hasTag(name) &&
        (tagSearchKey(name).includes(tagSearchKey(current)) ||
          key.includes(tagSearchKey(current))),
    )
    .slice(0, 5);
  function add(name: string) {
    if (full || disabled) return;
    if (!hasTag(name)) setTags([...tags, name]);
    setText("");
  }
  return (
    <div className="channel-tag-editor">
      <Field label={t("chat.tags")}>
        <div className="channel-tag-input">
          <Input
            value={text}
            placeholder={t("chat.tagPlaceholder")}
            disabled={full || disabled}
            onChange={(event) => setText(event.currentTarget.value)}
            onKeyDown={(event) => {
              if (
                event.key === "Enter" &&
                text &&
                !event.nativeEvent.isComposing
              ) {
                event.preventDefault();
                if (canAdd) add(current);
              }
            }}
          />
          <Button
            disabled={!canAdd || full || disabled}
            onClick={() => add(current)}
          >
            {t("common.add")}
          </Button>
        </div>
      </Field>
      {!!tags.length && (
        <div className="channel-tag-chips">
          {tags.map((name, i) => (
            <Button
              key={name}
              variant="quiet"
              size="sm"
              disabled={disabled}
              aria-label={t("common.removeNamed", { name })}
              onClick={() => setTags(tags.filter((_, index) => index !== i))}
            >
              <bdi>{name}</bdi> <span aria-hidden="true">×</span>
            </Button>
          ))}
        </div>
      )}
      {!full && !!visible.length && (
        <div
          className="channel-tag-suggestions"
          aria-label={t("chat.suggestedTags")}
        >
          {visible.map(({ key, name }) => (
            <Button
              key={key}
              variant="quiet"
              size="sm"
              disabled={disabled}
              onClick={() => add(name)}
            >
              <bdi>{name}</bdi> +
            </Button>
          ))}
        </div>
      )}
    </div>
  );
}
