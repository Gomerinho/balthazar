import { TextInput, type TextInputProps } from '@astryxdesign/core/TextInput'

/**
 * Sanitize a raw keystroke value to a tolerant numeric string: digits, every
 * "." and "," as typed (parseAmount decides which one is the decimal separator,
 * so "12.500,50" keeps its thousands), and an optional leading minus sign.
 * Everything else is dropped.
 */
function sanitizeNumeric(raw: string): string {
  // Strip anything that is not a digit, separator or minus.
  let cleaned = raw.replace(/[^\d.,-]/g, '')
  // Keep only a leading minus (drop any other "-").
  const negative = cleaned.startsWith('-')
  cleaned = cleaned.replace(/-/g, '')
  return (negative ? '-' : '') + cleaned
}

/**
 * The same tolerant number entry as an Astryx field, for the redesigned dialogs: a label, an
 * optional hint and its error under it. The value stays the typed text, parsed by `parseAmount` on
 * save, so "12,5", "12.5" and "1 234,50" all read as the member meant. Astryx's NumberInput was
 * passed over: it shows `String(value)` at rest ("12.5" in French) and writes a small crypto
 * price as "1e-7", which it then cannot read back.
 *
 * It shows its value whatever privacy mode says, so `unmasked` names why that gives no amount away.
 * An amount is a `PrivateAmountField`.
 */
function NumericField({
  onChange,
  inputMode = 'decimal',
  unmasked: _why,
  ...props
}: Omit<TextInputProps, 'onChange' | 'type'> & {
  onChange: (value: string) => void
  unmasked: 'rate' | 'count' | 'quote' | 'its caller masks it'
}) {
  return (
    <TextInput
      {...props}
      type="text"
      inputMode={inputMode}
      autoComplete={props.autoComplete ?? 'off'}
      onChange={(value) => onChange(sanitizeNumeric(value))}
    />
  )
}

export { NumericField }
