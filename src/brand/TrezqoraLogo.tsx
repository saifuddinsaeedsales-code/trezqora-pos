/** TREZQORA mark: a globe (meridians and parallels) around a medical plus, with the wordmark. Inline SVG, offline. */
export default function TrezqoraLogo({ size = "md", wordmark = true }: { size?: "md" | "lg"; wordmark?: boolean }) {
  const mark = size === "lg" ? "h-14 w-14" : "h-8 w-8";
  return (
    <span className="inline-flex items-center gap-2">
      <svg viewBox="0 0 48 48" className={`${mark} shrink-0`} role={wordmark ? undefined : "img"} aria-hidden={wordmark ? true : undefined} aria-label={wordmark ? undefined : "TREZQORA"}>
        <g fill="none" stroke="var(--color-accent)" strokeLinecap="round">
          <circle cx="24" cy="24" r="21.5" strokeWidth="2.5" />
          <g strokeWidth="1.2" opacity="0.55">
            <ellipse cx="24" cy="24" rx="12.5" ry="21.5" />
            <path d="M24 2.5V45.5M2.5 24H45.5" />
            <path d="M6.5 11.5Q24 18.5 41.5 11.5M6.5 36.5Q24 29.5 41.5 36.5" />
          </g>
        </g>
        <path d="M20 12.5h8V20h7.5v8H28v7.5h-8V28h-7.5v-8H20z" fill="var(--color-accent)" stroke="var(--color-field)" strokeWidth="2.5" strokeLinejoin="round" />
      </svg>
      {wordmark && (
        <span className={`font-bold tracking-[0.18em] text-ink ${size === "lg" ? "text-3xl" : "text-lg"}`}>
          TREZ<span className="text-accent">Q</span>ORA
        </span>
      )}
    </span>
  );
}
