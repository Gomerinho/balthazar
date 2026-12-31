import { Heading } from '@astryxdesign/core/Heading'
import { Text } from '@astryxdesign/core/Text'
import { BackLink, type BackLinkProps } from '@/components/shared/BackLink'

type PageHeaderBack = Pick<BackLinkProps, 'to' | 'label' | 'ignoreState'>

interface PageHeaderProps {
  /** What the page is about, above its title (an account's type and bank). Left out on most pages. */
  surtitle?: string
  title: string
  actions?: React.ReactNode
  back?: PageHeaderBack
  /** Keeps the actions on the title's line on a phone too: for icons beside a short title. */
  actionsBeside?: boolean
}

/**
 * A page's title, its actions and, on a detail page, its way back. Pages used to carry today's
 * date above their title by default: the same line at the head of every screen, details
 * included, that said nothing about the page.
 *
 * Its bottom margin is the one gap between the title and the page, the same on every page, so
 * the first card starts level with the menu's first item. Stack it with `space-y-*`, never a flex
 * `gap-*`: a gap adds to the margin (48 px under the title on Budget, 40 on Family, against 24
 * on Home), while `space-y` gives way to it.
 */
export function PageHeader({ surtitle, title, actions, back, actionsBeside }: PageHeaderProps) {
  const titleBlock = (
    <div className="min-w-0">
      {/* The classes keep two sizes Astryx has no step for: 13 px, and a 28 px bold title. */}
      {surtitle && (
        <Text
          as="p"
          display="block"
          color="secondary"
          className="mb-1 text-[13px]/normal font-medium"
        >
          {surtitle}
        </Text>
      )}
      <Heading
        level={1}
        maxLines={2}
        textWrap="balance"
        className="text-[28px] leading-[1.2] font-bold"
      >
        {title}
      </Heading>
    </div>
  )

  // The actions sit beside the title only from 40rem of header width, read from the header
  // itself (a container query). From 768px the sidebar leaves the content column about 420px,
  // and the old viewport `sm:` row gave the actions their full width first: an account's three
  // buttons crushed its title to a letter a line. Beside the title, they line up with its last
  // line, under a surtitle when there is one, while the title keeps the top of the row: a taller
  // button must not move it from one page to the next.
  const actionsBlock = actions && (
    <div className="flex shrink-0 flex-wrap items-center gap-2 @[40rem]:self-end">{actions}</div>
  )
  const row = actionsBeside
    ? 'flex items-start justify-between gap-4'
    : 'flex flex-col gap-3 @[40rem]:flex-row @[40rem]:items-start @[40rem]:justify-between @[40rem]:gap-4'

  if (!back) {
    return (
      <div className="@container mb-[var(--page-header-gap)] md:min-h-[var(--page-header-height)]">
        <div className={row}>
          {titleBlock}
          {actionsBlock}
        </div>
      </div>
    )
  }

  return (
    <div className="@container mb-[var(--page-header-gap)] space-y-1.5 md:min-h-[var(--page-header-height)]">
      <div>
        <BackLink to={back.to} label={back.label} ignoreState={back.ignoreState} />
      </div>
      <div className={row}>
        {titleBlock}
        {actionsBlock}
      </div>
    </div>
  )
}
