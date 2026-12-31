import { PiggyBankIcon } from '@phosphor-icons/react'
import { SidecarSessionPanel } from './SidecarSessionPanel'

export function FortuneoPanel({ onConnected }: { onConnected?: () => void } = {}) {
  return (
    <SidecarSessionPanel
      provider="fortuneo"
      translationPrefix="sync.fortuneo"
      fieldIdPrefix="fortuneo"
      loginIcon={PiggyBankIcon}
      onConnected={onConnected}
    />
  )
}
