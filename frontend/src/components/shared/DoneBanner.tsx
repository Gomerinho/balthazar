import type { ComponentProps } from 'react'
import { Banner } from '@astryxdesign/core/Banner'
import { Icon } from '@astryxdesign/core/Icon'
import { CheckCircleIcon } from '@phosphor-icons/react'

/** Something went well: a check and words. Astryx's success banner is green, which is for a gain. */
export function DoneBanner(props: Omit<ComponentProps<typeof Banner>, 'status' | 'icon'>) {
  return <Banner {...props} status="info" icon={<Icon icon={CheckCircleIcon} />} />
}
