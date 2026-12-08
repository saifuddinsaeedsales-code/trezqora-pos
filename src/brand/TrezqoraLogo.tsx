/** TREZQORA mark: a fine wireframe globe with a raised medical plus, with the wordmark. Inline SVG, offline. */
export function GlobeCross({ className, label }: { className: string; label?: string }) {
  return (
    <svg viewBox="0 0 100 100" className={`${className} shrink-0`} role={label ? "img" : undefined} aria-label={label} aria-hidden={label ? undefined : true}>
      <g fill="none" stroke="var(--color-mute)" strokeWidth="1.8" opacity="0.6">
        <circle cx="50" cy="50" r="47" />
        <ellipse cx="50" cy="50" rx="31" ry="47" />
        <ellipse cx="50" cy="50" rx="13" ry="47" />
        <path d="M3 50H97M10 27Q50 39 90 27M10 73Q50 61 90 73" />
      </g>
      <path d="M40 24h22v18h18v22H62v18H40V64H22V42h18Z" fill="#a8761f" />
      <path d="M38 22h22v18h18v22H60v18H38V62H20V40h18Z" fill="var(--color-accent)" />
    </svg>
  );
}

export default function TrezqoraLogo({ size = "md", wordmark = true }: { size?: "md" | "lg"; wordmark?: boolean }) {
  return (
    <span className="inline-flex items-center gap-2">
      <GlobeCross className={size === "lg" ? "h-16 w-16" : "h-9 w-9"} label={wordmark ? undefined : "TREZQORA"} />
      {wordmark && (
        <span className={`font-bold tracking-[0.18em] text-ink ${size === "lg" ? "text-3xl" : "text-lg"}`}>
          TREZ<span className="text-accent">Q</span>ORA
        </span>
      )}
    </span>
  );
}
