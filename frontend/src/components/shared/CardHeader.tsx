import type { ReactNode } from 'react'
import { Button } from '@astryxdesign/core/Button'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { Text } from '@astryxdesign/core/Text'

/**
 * The "see more" link of a card: ghost and small, with a full touch target. A ghost button keeps
 * 12 px of padding around its label; pulling it out by as much lands its caret on the content
 * edge, where the amounts and chevrons below end.
 */
export function CardLink({ label, href }: { label: string; href: string }) {
  return (
    <Button
      label={label}
      variant="ghost"
      size="sm"
      endContent={<Icon icon="chevronRight" />}
      href={href}
      className="picsou-touch-hit -me-3 max-w-none"
    />
  )
}

/**
 * A card's title row: the heading, and the card's own actions at its end, with an optional
 * line under them. On a phone the actions drop under the heading, still at the end, rather than
 * break it over two lines. A card that holds nothing else ends on it without a gap of its own.
 *
 * `help` explains what the card is about, behind an info icon beside the title: an explanation
 * read once should not stay on screen as a line under every title. `hint` stays for a line that
 * says something about the member's own data (how many rules, the next sync), read each visit.
 *
 * A ghost button in `actions` takes `-me-3 max-w-none`, as `CardLink` does (without the second,
 * Astryx's own maximum shrinks it instead of letting it out); a control with its own edge (a
 * period choice, a filled button) stays on the content edge.
 */
export function CardHeader({
  title,
  hint,
  help,
  actions,
  children,
}: {
  title: string
  hint?: ReactNode
  help?: string
  actions?: ReactNode
  /** What stands after the title: a state of the card's figures. */
  children?: ReactNode
}) {
  return (
    <div className="mb-3 flex flex-col gap-1 last:mb-0">
      <div className="flex min-h-8 flex-wrap items-center justify-between gap-x-3 gap-y-2">
        <div className="flex min-w-0 items-center gap-1.5">
          <Heading level={2}>{title}</Heading>
          {help && <InfoTip label={title} content={help} />}
          {children}
        </div>
        {actions && <div className="ms-auto flex shrink-0 items-center gap-2">{actions}</div>}
      </div>
      {hint && (
        <Text type="supporting" color="secondary">
          {hint}
        </Text>
      )}
    </div>
  )
}
