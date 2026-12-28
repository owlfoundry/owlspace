import { useState } from "react";
import { canonicalFilePath, pickedFiles } from "../../api/file-paths";
import { spaceFileManifest } from "../../api/files";
import { droppedPageFiles } from "../../api/page-preflight";
import type { PagesScope } from "../../api/pages";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  FilePickButton,
  FormActions,
  Input,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import { ValidationError } from "../../i18n/validation-error.ts";
import type { PublishSource } from "./PublishPageDialog";

export function PageSourcePicker({
  scope,
  title,
  choose,
  close,
}: {
  scope: PagesScope;
  title: string;
  choose: (_source: PublishSource) => void;
  close: () => void;
}) {
  const { t } = useLocale();
  const local = (files: FileList) => choose({ local: pickedFiles(files) });
  const action = useAction();
  const [space, setSpace] = useState(false);
  return (
    <Dialog open title={title} close={close} dismissible={!action.pending}>
      <div className="stack">
        <div
          className="page-source-drop"
          onDragOver={(event) => {
            if (event.dataTransfer.types.includes("Files"))
              event.preventDefault();
          }}
          onDrop={(event) => {
            if (!event.dataTransfer.types.includes("Files")) return;
            event.preventDefault();
            event.stopPropagation();
            const files = droppedPageFiles(event.dataTransfer);
            void action.run(async () => {
              const selection = await files;
              if (!selection.local.length)
                throw new ValidationError("validation.pageSourceType");
              choose(selection);
            });
          }}
        >
          <strong>{t("pages.dropSource")}</strong>
          <span className="meta">{t("pages.sourceFormats")}</span>
          <div className="row collab-wrap">
            <FilePickButton accept=".md,.html,.htm" onFiles={local}>
              {t("pages.chooseFile")}
            </FilePickButton>
            <FilePickButton directory onFiles={local}>
              {t("pages.chooseFolder")}
            </FilePickButton>
          </div>
        </div>
        <ErrorState error={action.error} />
        {space ? (
          <form
            className="stack"
            onSubmit={(event) => {
              event.preventDefault();
              const raw = field(
                new FormData(event.currentTarget),
                "path",
              ).trim();
              void action.run(async () => {
                const path = canonicalFilePath(raw.replace(/\/$/, ""));
                const kind = /\.md$/i.test(path) ? "markdown" : "website";
                const isFile =
                  /\.(?:md|html?)$/i.test(path) &&
                  !raw.endsWith("/") &&
                  (await spaceFileManifest(scope, [path])).items.some(
                    (item) => !!item.current_version,
                  );
                choose({
                  path,
                  kind: isFile ? kind : "website",
                  directory: !isFile,
                });
              });
            }}
          >
            <Field label={t("pages.spaceSource")}>
              <Input name="path" placeholder="public/" dir="ltr" required />
            </Field>
            <FormActions>
              <Button type="submit" disabled={action.pending}>
                {t("pages.reviewSource")}
              </Button>
            </FormActions>
          </form>
        ) : (
          <Button variant="quiet" onClick={() => setSpace(true)}>
            {t("pages.fromSpaceFiles")}
          </Button>
        )}
      </div>
    </Dialog>
  );
}
