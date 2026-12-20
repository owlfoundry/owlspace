import { Icon, type IconName } from "../../components/ui/Icon";

function fileIcon(name: string, contentType?: string): IconName {
  const extension = /\.([^./]+)$/.exec(name)?.[1]?.toLowerCase() ?? "";
  if (["csv", "tsv", "xlsx", "ods"].includes(extension)) return "fileTable";
  if (
    contentType?.startsWith("image/") ||
    ["png", "jpg", "jpeg", "gif", "svg", "webp"].includes(extension)
  )
    return "fileImage";
  if (
    contentType?.startsWith("audio/") ||
    contentType?.startsWith("video/") ||
    ["mp3", "wav", "mp4", "webm", "mov"].includes(extension)
  )
    return "fileMedia";
  if (
    contentType?.startsWith("text/") ||
    ["txt", "md", "pdf", "docx"].includes(extension)
  )
    return "fileText";
  return "file";
}

export function FileMark({
  name,
  contentType,
}: {
  name: string;
  contentType?: string;
}) {
  return (
    <span className="file-mark">
      <Icon name={fileIcon(name, contentType)} />
    </span>
  );
}
