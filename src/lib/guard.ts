import { useEffect, useRef } from "react";

/** Forms with typed-but-unsaved entries register here, so navigation can ask before throwing them away. */
const dirty = new Map<symbol, string>();
export const unsavedLabels = () => [...new Set(dirty.values())];

export function useUnsaved(label: string, isDirty: boolean) {
  const id = useRef(Symbol(label)).current;
  useEffect(() => {
    if (isDirty) dirty.set(id, label);
    else dirty.delete(id);
    return () => { dirty.delete(id); };
  }, [id, label, isDirty]);
}

/** Esc order: an open dropdown first, then an open modal; only then does the shell leave the screen. */
type Layer = { kind: "dropdown" | "modal"; close: () => void };
const layers: Layer[] = [];

export function closeTopLayer(): boolean {
  const top = [...layers].reverse().find((l) => l.kind === "dropdown") ?? layers[layers.length - 1];
  if (!top) return false;
  top.close();
  return true;
}

export function useEscLayer(open: boolean, kind: Layer["kind"], close: () => void) {
  const fn = useRef(close);
  fn.current = close;
  useEffect(() => {
    if (!open) return;
    const layer: Layer = { kind, close: () => fn.current() };
    layers.push(layer);
    return () => { layers.splice(layers.indexOf(layer), 1); };
  }, [open, kind]);
}
