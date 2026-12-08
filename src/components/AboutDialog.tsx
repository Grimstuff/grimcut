import { AboutDialog as SharedAboutDialog } from "@grimdeck/kit/AboutDialog";

export function AboutDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  return (
    <SharedAboutDialog
      open={open}
      onClose={onClose}
      appName="Grimcut"
      fallbackVersion="0.2.19"
      blurb="A simple local video editor. Cut, overlay, export."
      meta="Built with Tauri, React, and FFmpeg."
    />
  );
}
