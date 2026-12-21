/**
 * A stop dragged in the camera view becomes an edit of the scene's camera block, saved as a revision: dropped on
 * another element (its data-mosio-id) the stop aims there; dropped anywhere else the shot's framing shifts by the drag.
 */
import type { Player } from "@mosio/player";
import type { ToastQueue } from "@mosio/ui";
import type { StudioController } from "./controller.ts";
import { nudgeShot, retargetStop } from "./camera-edit.ts";
import { userMessage } from "./errors.ts";

export function listenCameraDrops(player: Player, controller: StudioController, toasts: ToastQueue): () => void {
  return player.events.on("camerastop", (e) => {
    void (async () => {
      // the overlay found the element under the drop point (the smallest one that is not the stop's own target)
      const id = e.target;
      try {
        if (id) await controller.editSceneSource(e.sceneId, (t) => retargetStop(t, e.shot, e.stop, id), `Camera: stop ${e.stop + 1} of shot #${e.shot} aims at ${id}`);
        // the camera centre follows the drag, so the framing offset (frame px) goes the other way, at the stop's zoom
        else await controller.editSceneSource(e.sceneId, (t) => nudgeShot(t, e.shot, -e.delta.x * e.zoom, -e.delta.y * e.zoom), `Camera: shift the framing of shot #${e.shot}`);
      } catch (err) {
        toasts.show({ tone: "error", message: `Could not change the camera. ${userMessage(err)}` });
      }
    })();
  });
}
