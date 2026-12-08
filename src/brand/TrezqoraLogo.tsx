/** TREZQORA mark: a wireframe globe with a medical plus inside it, with the wordmark. Inline SVG, offline. */
export function GlobeCross({ className, label }: { className: string; label?: string }) {
  return (
    <svg viewBox="0 0 100 100" className={`${className} shrink-0`} role={label ? "img" : undefined} aria-label={label} aria-hidden={label ? undefined : true}>
      <g fill="none" stroke="var(--color-mute)" strokeWidth="2.4" opacity="0.85">
        <circle cx="50" cy="50" r="47" />
        <ellipse cx="50" cy="50" rx="30" ry="47" />
        <path d="M3 50H20M80 50H97M9 27Q50 33 91 27M9 73Q50 67 91 73M50 3V30M50 70V97" />
      </g>
      <path d="M45.5 35.5h12v10h10v12h-10v10h-12v-10h-10v-12h10Z" fill="#a8761f" />
      <path d="M44 34h12v10h10v12H56v10H44V56H34V44h10Z" fill="var(--color-accent)" />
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
