import { useEffect, useRef, useState } from "react";
import { formatBytes } from "../../api/format";
import { Button } from "./Button";
import { useFieldLabel } from "./Field";
import { Icon } from "./Icon";

export function FileDropzone({
  name,
  required,
  disabled,
}: {
  name: string;
  required?: boolean;
  disabled?: boolean;
}) {
  const label = useFieldLabel();
  const input = useRef<HTMLInputElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const [file, setFile] = useState<File>();
  const [dragging, setDragging] = useState(false);
  const [invalid, setInvalid] = useState(false);
  useEffect(() => {
    const form = input.current?.form;
    const reset = () => {
      setFile(undefined);
      setInvalid(false);
    };
    form?.addEventListener("reset", reset);
    return () => form?.removeEventListener("reset", reset);
  }, []);
  function remove() {
    if (disabled || input.current?.matches(":disabled")) return;
    if (input.current) input.current.value = "";
    setFile(undefined);
    button.current?.focus();
  }
  return (
    <div
      className="file-dropzone"
      data-dragging={dragging}
      data-selected={Boolean(file)}
      onDragOver={(event) => {
        if (!event.dataTransfer.types.includes("Files")) return;
        event.preventDefault();
        if (!disabled && !input.current?.matches(":disabled"))
          setDragging(true);
      }}
      onDragLeave={(event) => {
        if (!(
          event.relatedTarget instanceof Node &&
          event.currentTarget.contains(event.relatedTarget)
        ))
          setDragging(false);
      }}
      onDrop={(event) => {
        if (!event.dataTransfer.types.includes("Files")) return;
        event.preventDefault();
        setDragging(false);
        if (disabled || !input.current || input.current.matches(":disabled"))
          return;
        const selected = event.dataTransfer.files[0];
        if (!selected) return;
        const transfer = new DataTransfer();
        transfer.items.add(selected);
        input.current.files = transfer.files;
        setFile(selected);
        setInvalid(false);
      }}
    >
      <input
        className="sr-only"
        ref={input}
        type="file"
        name={name}
        tabIndex={-1}
        aria-hidden="true"
        required={required}
        disabled={disabled}
        onChange={({ currentTarget }) => {
          setFile(currentTarget.files?.[0]);
          setInvalid(false);
        }}
        onInvalid={(event) => {
          event.preventDefault();
          setInvalid(true);
          button.current?.focus();
        }}
      />
      <button
        ref={button}
        type="button"
        className="file-dropzone-trigger"
        aria-describedby={label["aria-describedby"]}
        aria-invalid={invalid || undefined}
        disabled={disabled}
        onClick={() => {
          if (!disabled && !input.current?.matches(":disabled"))
            input.current?.click();
        }}
      >
        <Icon name="upload" />
        {file ? (
          <span>
            <strong>{file.name}</strong>
            <small>{formatBytes(file.size)} · Change file</small>
          </span>
        ) : (
          <span>
            <strong>Choose a file</strong>
            <small>or drag it here</small>
          </span>
        )}
      </button>
      {file && (
        <Button
          variant="quiet"
          size="sm"
          icon={<Icon name="close" />}
          aria-label={`Remove ${file.name}`}
          disabled={disabled}
          onClick={remove}
        />
      )}
      {invalid && (
        <small role="alert" className="picker-error">
          Choose a file to upload.
        </small>
      )}
    </div>
  );
}

type AttachmentChip = {
  key: string;
  name: string;
  detail?: string | undefined;
  remove: () => void;
};

export function InlineFileTrigger({
  disabled,
  multiple = true,
  onFiles,
  attachments = [],
}: {
  disabled?: boolean | undefined;
  multiple?: boolean;
  onFiles: (_files: File[]) => void;
  attachments?: readonly AttachmentChip[];
}) {
  const input = useRef<HTMLInputElement>(null);
  return (
    <div className="inline-attachments">
      <input
        className="sr-only"
        ref={input}
        type="file"
        tabIndex={-1}
        aria-hidden="true"
        multiple={multiple}
        disabled={disabled}
        onChange={({ currentTarget }) => {
          const files = Array.from(currentTarget.files ?? []);
          currentTarget.value = "";
          if (files.length) onFiles(files);
        }}
      />
      <Button
        variant="quiet"
        size="sm"
        disabled={disabled}
        aria-label="Add attachments"
        title="Add attachments"
        icon={<Icon name="attachment" />}
        onClick={() => input.current?.click()}
      />
      {attachments.length > 0 && (
        <div className="picker-chips">
          {attachments.map((attachment) => (
            <button
              className="picker-chip"
              key={attachment.key}
              type="button"
              disabled={disabled}
              title={attachment.detail}
              aria-label={`Remove ${attachment.name}`}
              onClick={attachment.remove}
            >
              <span>{attachment.name}</span>
              <Icon name="close" />
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
