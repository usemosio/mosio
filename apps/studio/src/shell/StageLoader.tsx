/**
 * Over the preview while a scene document loads after the boot screen has gone (an agent's change reloading a scene,
 * a seek into a scene not loaded yet): the boot screen's scanning playhead and which scenes it waits for. Shown only
 * after a short wait, so a fast load never flickers.
 */
import { useEffect, useState, useSyncExternalStore } from "react";
import { useStudio, useStudioContext } from "../state/react.ts";
import { bootMessage } from "./boot-loader.ts";

const SHOW_AFTER_MS = 300;

export function StageLoader() {
  const { player } = useStudioContext();
  const loading = useSyncExternalStore(
    (f) => player.store.select((s) => s.loadingScenes.join("\n"), f),
    () => player.store.get().loadingScenes.join("\n"),
  );
  const names = useStudio((s) => Object.fromEntries((s.project?.snapshot?.scenes ?? []).map((x) => [x.id, x.title?.trim() || x.id])));
  const [shown, setShown] = useState(false);
  useEffect(() => {
    if (!loading) return void setShown(false);
    const t = setTimeout(() => setShown(true), SHOW_AFTER_MS);
    return () => clearTimeout(t);
  }, [loading]);
  if (!shown || !loading) return null;
  const text = bootMessage({ busy: null, projectLoading: false, status: "ready", loadingScenes: loading.split("\n"), sceneNames: names });
  return (
    <div className="ap-stage-loader" data-testid="stage-loader">
      <div className="ap-stage-card" role="status">
        <div className="ap-scan" aria-hidden>
          <span />
        </div>
        {text}
      </div>
    </div>
  );
}
