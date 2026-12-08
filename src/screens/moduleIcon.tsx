/** One simple line icon per command-tree branch, used by the tree and the module heading. */
const PATHS: Record<string, string> = {
  "01": "M3 4h3l2 11h10l2-8H7M10 20h.01M17 20h.01",
  "02": "M10.5 3.5a5 5 0 0 1 7 7l-7 7a5 5 0 0 1-7-7zM7 7l7 7",
  "03": "M3 6h11v10H3zM14 10h4l3 3v3h-7M7 19h.01M17 19h.01",
  "04": "M12 3l8 4v10l-8 4-8-4V7zM4 7l8 4 8-4M12 11v10",
  "05": "M3 7h18v12H3zM3 7l13-4v4M16 13h2",
  "06": "M12 3l8 3v6c0 5-4 8-8 9-4-1-8-4-8-9V6zM9 12l2 2 4-4",
};

export function ModuleIcon({ branch, className = "h-4 w-4" }: { branch: string; className?: string }) {
  return (
    <svg aria-hidden="true" viewBox="0 0 24 24" className={`${className} shrink-0`} fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round">
      <path d={PATHS[branch] ?? PATHS["06"]} />
    </svg>
  );
}
