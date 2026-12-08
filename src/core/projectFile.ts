import { DEFAULT_SUB_STYLE, type SubStyle, type VideoProject } from "./types";

export const PROJECT_FORMAT = "grimcut-project";
export const PROJECT_VERSION = 1;

export type GrimcutProjectFile = {
  format: typeof PROJECT_FORMAT;
  version: number;
  project: VideoProject;
  collapseBlank: boolean;
  burnSubs: boolean;
  burnSubIndex: number;
  subStyle: SubStyle;
  audioTrackIndex: number;
  playhead: number;
};

export function isProjectFilePath(path: string): boolean {
  return /\.grimcut$/i.test(path.trim());
}

export function suggestedProjectPath(sourcePath: string): string {
  const trimmed = sourcePath.trim();
  if (!trimmed) return "project.grimcut";
  if (/\.[^\\/]+$/.test(trimmed)) {
    return trimmed.replace(/\.[^\\/]+$/, ".grimcut");
  }
  return `${trimmed}.grimcut`;
}

export function serializeProjectFile(data: Omit<GrimcutProjectFile, "format" | "version">): string {
  const payload: GrimcutProjectFile = {
    format: PROJECT_FORMAT,
    version: PROJECT_VERSION,
    ...data,
  };
  return JSON.stringify(payload, null, 2) + "\n";
}

export function parseProjectFile(raw: string): GrimcutProjectFile {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    throw new Error("That file is not valid Grimcut project JSON.");
  }
  if (!parsed || typeof parsed !== "object") {
    throw new Error("Invalid Grimcut project file.");
  }
  const obj = parsed as Record<string, unknown>;
  if (obj.format !== PROJECT_FORMAT) {
    throw new Error("That file is not a Grimcut project.");
  }
  if (typeof obj.version !== "number" || obj.version > PROJECT_VERSION) {
    throw new Error(`Unsupported Grimcut project version (${String(obj.version)}). Update Grimcut to open it.`);
  }
  const proj = obj.project as Record<string, unknown> | undefined;
  if (
    !proj ||
    typeof proj !== "object" ||
    typeof proj.sourcePath !== "string" ||
    !proj.sourcePath.trim() ||
    !Array.isArray(proj.clips)
  ) {
    throw new Error("Grimcut project is missing its source video or clip list.");
  }
  const subRaw = (obj.subStyle && typeof obj.subStyle === "object" ? obj.subStyle : {}) as Partial<SubStyle>;
  return {
    format: PROJECT_FORMAT,
    version: obj.version,
    project: {
      sourcePath: proj.sourcePath,
      sourceDuration: typeof proj.sourceDuration === "number" && proj.sourceDuration > 0 ? proj.sourceDuration : 1,
      canvasWidth: typeof proj.canvasWidth === "number" && proj.canvasWidth > 1 ? proj.canvasWidth : 1920,
      canvasHeight: typeof proj.canvasHeight === "number" && proj.canvasHeight > 1 ? proj.canvasHeight : 1080,
      clips: proj.clips as VideoProject["clips"],
    },
    collapseBlank: Boolean(obj.collapseBlank),
    burnSubs: Boolean(obj.burnSubs),
    burnSubIndex: typeof obj.burnSubIndex === "number" ? obj.burnSubIndex : -1,
    subStyle: { ...DEFAULT_SUB_STYLE, ...subRaw },
    audioTrackIndex: typeof obj.audioTrackIndex === "number" ? obj.audioTrackIndex : -1,
    playhead: typeof obj.playhead === "number" && Number.isFinite(obj.playhead) && obj.playhead >= 0 ? obj.playhead : 0,
  };
}

/** Unique non-primary media file paths referenced by overlay clips. */
export function extraSourcePaths(project: VideoProject): string[] {
  const seen = new Set<string>([project.sourcePath]);
  const out: string[] = [];
  for (const c of project.clips) {
    if (c.sourcePath && !seen.has(c.sourcePath)) {
      seen.add(c.sourcePath);
      out.push(c.sourcePath);
    }
  }
  return out;
}
