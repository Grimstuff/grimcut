import { openUrl } from "@tauri-apps/plugin-opener";
import { createUpdater } from "@grimdeck/kit/updates";

export type { UpdatePhase, UpdateState } from "@grimdeck/kit/updates";

const RELEASES_URL = "https://github.com/Grimstuff/grimcut/releases/latest";

export const grimcutUpdater = createUpdater({
  openReleasesPage: () => openUrl(RELEASES_URL),
});

export const {
  useUpdateState,
  checkForUpdates,
  installUpdate,
  openDownloadPage,
  closeUpdateDialog,
} = grimcutUpdater;
