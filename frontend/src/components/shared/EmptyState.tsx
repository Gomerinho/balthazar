import { PackageIcon } from '@phosphor-icons/react'
import { Button } from '@astryxdesign/core/Button'
import { Heading } from '@astryxdesign/core/Heading'
import { Text } from '@astryxdesign/core/Text'
import { cn } from '@/lib/utils'

interface EmptyStateProps {
  icon?: React.ReactNode
  title: string
  /** 2 under the page's title; 3 inside a card or a dialog that has its own title. */
  headingLevel?: 2 | 3
  description?: string
  className?: string
  action?: {
    label: string
    onClick: () => void
  }
}

export function EmptyState({
  icon,
  title,
  headingLevel = 2,
  description,
  className,
  action,
}: EmptyStateProps) {
  return (
    <div className={cn('flex flex-col items-center justify-center py-12 text-center', className)}>
      <div className="mb-4 text-muted-foreground/50">
        {icon || <PackageIcon className="size-12" />}
      </div>
      {/* The classes keep the size: Astryx's own steps grow on a phone. */}
      <Heading level={headingLevel} className="text-base font-semibold">
        {title}
      </Heading>
      {description && (
        <Text as="p" color="secondary" className="mt-1.5 max-w-md text-sm/relaxed">
          {description}
        </Text>
      )}
      {action && (
        // Secondary: an empty list's way out is never the page's main action.
        <Button
          label={action.label}
          variant="secondary"
          onClick={action.onClick}
          className="mt-4"
        />
      )}
    </div>
  )
}
