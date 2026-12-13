import { Option, Select } from "../components/ui";
import { useLocale } from "./provider";

export function LanguagePicker() {
  const { preference, setPreference, t } = useLocale();
  return (
    <Select
      aria-label={t("language")}
      value={preference}
      onValueChange={(value) => {
        if (value === "system" || value === "en" || value === "zh")
          setPreference(value);
      }}
    >
      <Option value="system">{t("language.system")}</Option>
      <Option value="en">English</Option>
      <Option value="zh">简体中文</Option>
    </Select>
  );
}
