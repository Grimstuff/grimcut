// Build a signed release and the updater manifest (latest.json).
//
//   npm run release              build, sign, stage files in release/v<version>/
//   npm run release -- --publish also create the GitHub release with gh

import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { runRelease } from "@grimdeck/kit/release";

runRelease({
  repo: "Grimstuff/grimcut",
  exeName: "grimcut.exe",
  root: resolve(dirname(fileURLToPath(import.meta.url)), ".."),
});
