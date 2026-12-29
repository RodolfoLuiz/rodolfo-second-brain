export const GESTURE_PAUSE = 150;

export interface Edges {
  start: boolean;
  end: boolean;
}

// `free`: the chapter scrolls by itself; `turn`: go past the edge; `hold`: ignore the rest of the gesture.
export type Step = "free" | "turn" | "hold";

// In pages every place is an edge, so each gesture turns exactly one.
export const EVERY_EDGE: Edges = { start: true, end: true };

export function createGestures(): (delta: number, time: number, edges: Edges) => Step {
  let last = Number.NEGATIVE_INFINITY;
  let forward = true;
  let turned = false;
  return (delta, time, edges) => {
    if (delta === 0) return turned ? "hold" : "free";
    const fresh = time - last > GESTURE_PAUSE || delta > 0 !== forward;
    last = time;
    forward = delta > 0;
    if (!fresh) return turned ? "hold" : "free";
    turned = forward ? edges.end : edges.start;
    return turned ? "turn" : "free";
  };
}
