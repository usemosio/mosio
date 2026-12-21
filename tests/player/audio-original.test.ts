/** A light copy of a sound that this browser cannot decode (AAC without a decoder) is fetched again as the original. */
import { describe, expect, it } from "vitest";
import { originalMediaUrl, withOriginalOnDecodeError } from "../../packages/player/src/audio.ts";

const encodingError = () => Object.assign(new Error("Unable to decode audio data"), { name: "EncodingError" });

describe("original media fallback", () => {
  it("asks for the original with mosio_original=1, keeping the query and hash", () => {
    expect(originalMediaUrl("https://s1-0.mosio.me/assets/sfx/bed.flac")).toBe("https://s1-0.mosio.me/assets/sfx/bed.flac?mosio_original=1");
    expect(originalMediaUrl("/a.flac?v=2#t")).toBe("/a.flac?v=2&mosio_original=1#t");
    expect(originalMediaUrl("/a.flac?mosio_original=1")).toBe("/a.flac?mosio_original=1");
  });

  it("retries once with the original after a decode error, and not after any other error", async () => {
    const asked: string[] = [];
    const proxyFails = async (u: string) => {
      asked.push(u);
      if (!u.includes("mosio_original=1")) throw encodingError();
      return "decoded";
    };
    expect(await withOriginalOnDecodeError("/bed.flac", proxyFails)).toBe("decoded");
    expect(asked).toEqual(["/bed.flac", "/bed.flac?mosio_original=1"]);

    asked.length = 0;
    const missing = async (u: string) => {
      asked.push(u);
      throw new Error("HTTP 404");
    };
    await expect(withOriginalOnDecodeError("/bed.flac", missing)).rejects.toThrow("HTTP 404");
    expect(asked).toEqual(["/bed.flac"]);

    asked.length = 0;
    const neverDecodes = async (u: string) => {
      asked.push(u);
      throw encodingError();
    };
    await expect(withOriginalOnDecodeError("/bed.flac", neverDecodes)).rejects.toThrow("Unable to decode");
    expect(asked).toEqual(["/bed.flac", "/bed.flac?mosio_original=1"]);
  });
});
