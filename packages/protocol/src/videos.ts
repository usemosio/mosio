/**
 * Several videos in one project, additive within protocol v2 (docs/design/MULTI-VIDEO.md, docs/PROJECT-FORMAT.md "Videos").
 *
 * A project with no `videos` block has one video, `main`. The Core (`mosio videos`) owns the manifest layout: clients
 * call these methods and pass `video_id`; they never edit `videos` in `mosio.json` themselves. A video id is a name
 * (`[a-z0-9][a-z0-9-]{0,31}`), never a cache input. `videos.duplicate` is a mutation (base revision and/or base tree,
 * one required, like `media.edit` scene ops); `videos.set_active` is not content (no revision, no base).
 */
import { z } from "zod";
import type { FrameRate } from "./time.ts";

export const VideoId = z.string().regex(/^[a-z0-9][a-z0-9-]{0,31}$/, "video id must be [a-z0-9][a-z0-9-]{0,31} (project.rs E_VIDEO_ID)");

const Fps = z.union([z.number(), z.looseObject({ num: z.number(), den: z.number() })]);

export const VideoInfo = z.object({
  id: z.string(),
  name: z.string().nullable(),
  primary: z.boolean(),
  /** the id recorded by `videos.set_active` */
  active: z.boolean(),
  /** `videos.default`, else the primary video */
  default: z.boolean(),
  width: z.int().positive(),
  height: z.int().positive(),
  fps: Fps,
  frames: z.int().nonnegative(),
  scenes: z.int().nonnegative(),
});
export type VideoInfoData = z.infer<typeof VideoInfo>;

export const VideosListResult = z.object({
  videos: z.array(VideoInfo),
  /** the recorded active video, or null */
  active: z.string().nullable(),
  default: z.string(),
  /** the video a call without `video_id` works on */
  selected: z.string(),
  tree: z.string(),
});

const Even = z.int().positive().refine((n) => n % 2 === 0, "size must be even (yuv420p)");

export const VideosParams = {
  list: z.strictObject({ project_id: z.string() }),
  duplicate: z.strictObject({
    project_id: z.string(),
    video_id: VideoId,
    new_id: VideoId,
    name: z.string().min(1).max(120).optional(),
    /** aspect ratio of the copy, `A:B` (keeps the source's pixel count); at most one of `ratio` and `size` */
    ratio: z.string().regex(/^[1-9][0-9]{0,3}:[1-9][0-9]{0,3}$/).optional(),
    size: z.strictObject({ width: Even, height: Even }).optional(),
  }).refine((p) => !(p.ratio && p.size), "give ratio or size, not both"),
  set_active: z.strictObject({ project_id: z.string(), video_id: VideoId, expect: VideoId.optional() }),
};

export const VideosDuplicateResult = z.looseObject({
  video: z.looseObject({ id: z.string(), name: z.string().nullable().optional(), width: z.int().positive(), height: z.int().positive() }),
  files: z.array(z.string()),
  /** the revision the duplicate recorded (the Core's `{ id, created }` is reported as its id) */
  revision: z.string().nullable(),
  tree: z.string(),
});

export const VideosSetActiveResult = z.object({ active: z.string(), previous: z.string() });

/** A video's frame rate as a reduced rational, for clients that need to convert time. */
export function videoRate(v: Pick<VideoInfoData, "fps">): FrameRate {
  return typeof v.fps === "number" ? { num: v.fps, den: 1 } : { num: Number(v.fps.num), den: Number(v.fps.den) };
}

export const VIDEOS_FEATURES = ["videos"] as const;
