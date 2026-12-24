import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Icon, Success } from "@/components/glaze/icon";
import "./motion.css";

// The hooks for the transitions in motion.css, adapted from transitions.dev (TP-ONB-12..14,
// TP-SETUP-07). The CSS owns the motion and Reduce Motion; these only set the state it keys on.

/**
 * A shake to play on a field when its value is refused. Spread `props` on the box that should
 * shake, and call `shake()` to play it from the start, even mid-shake.
 */
export function useShake(): {
  props: { className: string; ref: (box: HTMLDivElement | null) => void };
  shake: () => void;
} {
  const [shaking, setShaking] = useState(false);
  const frame = useRef<number | null>(null);
  const shake = useCallback(() => {
    // Off, then on in the next frame, so a second refusal restarts the animation.
    setShaking(false);
    if (frame.current !== null) cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => {
      frame.current = null;
      setShaking(true);
    });
  }, []);
  useEffect(
    () => () => {
      if (frame.current !== null) cancelAnimationFrame(frame.current);
    },
    [],
  );
  // A native listener: React's onAnimationEnd depends on the engine's event name. Only the
  // shake's own end counts, not a child's animation bubbling up.
  const ref = useCallback((box: HTMLDivElement | null) => {
    if (!box) return;
    const ended = (event: Event) => {
      if (event.target === box) setShaking(false);
    };
    box.addEventListener("animationend", ended);
    return () => box.removeEventListener("animationend", ended);
  }, []);
  return { props: { className: shaking ? "corral-shake is-shaking" : "corral-shake", ref }, shake };
}

/** Glaze's success glyph, drawn in with the check (transitions.dev "Success check"). */
export function ConnectedCheck() {
  return (
    <span className="corral-check" data-state="in" aria-hidden="true">
      <Icon icon={Success} size={14} />
    </span>
  );
}

/** Where a step comes in from (transitions.dev "Page side-by-side"). */
export type StepSide = "start" | "end";

/** A welcome step: it slides in from `from` when it mounts. */
export function Step({ from, children }: { from: StepSide; children: ReactNode }) {
  return (
    <div className="corral-step" data-from={from}>
      {children}
    </div>
  );
}
