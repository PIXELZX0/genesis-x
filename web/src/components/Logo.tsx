/** The brand's point colour: the red stroke of the mark. */
export const BRAND_RED = '#F5402C'

/**
 * The Genesis X mark: an X whose red stroke passes over the other. The lower stroke takes the current
 * text colour; the upper one is always red.
 */
export function LogoMark({ size = 24, className }: { size?: number; className?: string }) {
  return (
    <svg width={size} height={size} viewBox="0 0 32 32" aria-hidden className={className}>
      <path fill="currentColor" d="M10.969 17.933L3 28L10 28L14.469 22.354ZM29 4L22 4L17.531 9.646L21.031 14.067Z" />
      <path fill={BRAND_RED} d="M3 4L10 4L29 28L22 28Z" />
    </svg>
  )
}
