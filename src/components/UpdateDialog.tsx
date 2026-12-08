import { UpdateDialog as SharedUpdateDialog } from "@grimdeck/kit/UpdateDialog";
import { grimcutUpdater } from "../lib/updates";
import { useEditor } from "../store/editorStore";

export function UpdateDialog() {
  const hasEdit = useEditor((s) => s.project != null);
  const busy = useEditor((s) => s.busy);
  const installedHint = busy
    ? "Wait for the current export to finish before installing."
    : hasEdit
      ? "Grimcut will close, install and reopen. Save your project or export anything you need first."
      : "Grimcut will close, install and reopen.";

  return (
    <SharedUpdateDialog
      appName="Grimcut"
      updater={grimcutUpdater}
      installedHint={installedHint}
      installDisabled={busy}
    />
  );
}
