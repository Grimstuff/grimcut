import { describe, expect, it } from "vitest";
import { fromMedia } from "./project";
import {
  extraSourcePaths,
  isProjectFilePath,
  parseProjectFile,
  serializeProjectFile,
  suggestedProjectPath,
} from "./projectFile";
import { DEFAULT_SUB_STYLE, type MediaInfo } from "./types";

const media: MediaInfo = {
  path: "C:/videos/demo.mp4",
  duration: 12.5,
  width: 1920,
  height: 1080,
  hasAudio: true,
  keyframeTimes: [0, 4, 8],
};

describe("Grimcut project file serialization", () => {
  it("round-trips clips, motion keys, and project settings cleanly", () => {
    const project = fromMedia(media);
    project.clips[0].anim = [
      { id: "k1", t: 0, x: 0, y: 0, scale: 1, scaleX: 1, scaleY: 1, rotation: 0 },
      { id: "k2", t: 3, x: 120, y: -40, scale: 1.25, scaleX: 1.25, scaleY: 1.25, rotation: 15 },
    ];
    project.clips.push({
      id: "over1",
      kind: "video",
      layer: "over",
      timelineStart: 1,
      sourceStart: 0,
      sourceEnd: 3,
      linkGroup: null,
      sourcePath: "C:/videos/overlay.webm",
    });

    const json = serializeProjectFile({
      project,
      collapseBlank: true,
      burnSubs: true,
      burnSubIndex: 2,
      subStyle: { ...DEFAULT_SUB_STYLE, fontSize: 56 },
      audioTrackIndex: 1,
      playhead: 4.25,
    });
    const parsed = parseProjectFile(json);

    expect(parsed.project.sourcePath).toBe("C:/videos/demo.mp4");
    expect(parsed.project.clips).toHaveLength(3);
    expect(parsed.project.clips[0].anim).toHaveLength(2);
    expect(parsed.collapseBlank).toBe(true);
    expect(parsed.burnSubs).toBe(true);
    expect(parsed.burnSubIndex).toBe(2);
    expect(parsed.subStyle.fontSize).toBe(56);
    expect(parsed.audioTrackIndex).toBe(1);
    expect(parsed.playhead).toBeCloseTo(4.25);
    expect(extraSourcePaths(parsed.project)).toEqual(["C:/videos/overlay.webm"]);
  });

  it("identifies and suggests .grimcut paths", () => {
    expect(isProjectFilePath("C:/work/edit.grimcut")).toBe(true);
    expect(isProjectFilePath("C:/work/EDIT.GRIMCUT")).toBe(true);
    expect(isProjectFilePath("C:/work/edit.mp4")).toBe(false);
    expect(suggestedProjectPath("C:/work/clip.mp4")).toBe("C:/work/clip.grimcut");
  });

  it("rejects non-Grimcut JSON", () => {
    expect(() => parseProjectFile("{}")).toThrow(/not a Grimcut project/i);
    expect(() => parseProjectFile("not json")).toThrow(/not valid/i);
  });
});
