// The rules of this app that no stock rule covers, loaded by .oxlintrc.json (`jsPlugins`).
// Each message says what to do instead: it is the only place the rule is written.
import fs from 'node:fs'
import path from 'node:path'

const LOCALE = path.join(import.meta.dirname, 'src/i18n/locales/fr.json')
// A word of a sentence: not an address, a file, an acronym or the app's name.
const isWords = (text) =>
  /\p{Ll}{2,}/u.test(text.replace(/\S+:\/\/\S+|\S+\.\w+\b|Picsou|Balthazar/g, ''))
// What a member reads although it is not a child: Astryx and HTML name these the same way.
const TEXT_PROPS = new Set(['label', 'title', 'placeholder', 'description', 'alt', 'aria-label'])

const PALETTE =
  /(?:^|[\s:])(?:text|bg|border|ring|fill|stroke|from|via|to|divide|outline)-(?:gray|slate|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-\d{2,3}/
const CLASSES = [
  [
    PALETTE,
    'A raw palette colour ignores the theme: use a token of index.css, and signedAmountClass or POSITIVE_AMOUNT_CLASS for a gain.',
  ],
  [
    /(?:^|[\s:])transition-all(?:\s|$)/,
    'Name the properties that move (transition-colors, transition-transform).',
  ],
  [/(?:^|[\s:])bg-clip-text(?:\s|$)/, 'No gradient text: emphasis comes from weight or size.'],
  [
    /(?:^|[\s:])border-[lrse]-(?:[2-9]|\[)/,
    'No coloured stripe on one side: use a full border or a background tint.',
  ],
  [
    /(?:^|[\s:])(?:scrollbar-|\[scrollbar)/,
    'index.css hides every scrollbar: scroll with overflow-*-auto only.',
  ],
]
// Not `shadow-[...]`: the two there are draw a ring and a rule.
const SHADOW = /(?:^|[\s:])(?:shadow|drop-shadow)-(?:xs|sm|md|lg|xl|2xl)/

/** Calls `visit(text, node)` for every string and every fixed part of a template. */
const eachString = (visit) => ({
  Literal: (node) => typeof node.value === 'string' && visit(node.value, node),
  TemplateElement: (node) => visit(node.value.cooked ?? '', node),
})

const rule = (create) => ({ meta: { type: 'problem' }, create })

function keysOf(value, prefix, keys) {
  if (value !== null && typeof value === 'object') {
    keys.add(prefix)
    for (const [key, inner] of Object.entries(value)) {
      keysOf(inner, prefix ? `${prefix}.${key}` : key, keys)
    }
  } else {
    keys.add(prefix)
    keys.add(prefix.replace(/_(?:zero|one|two|few|many|other)$/, ''))
  }
  return keys
}

let keys
const translationKeys = () =>
  (keys ??= keysOf(JSON.parse(fs.readFileSync(LOCALE, 'utf8')), '', new Set()))

const isT = (callee) =>
  callee.type === 'Identifier'
    ? callee.name === 't'
    : callee.type === 'MemberExpression' &&
      callee.object.name === 'i18n' &&
      callee.property.name === 't'

const nameOf = (attribute) =>
  attribute.name.type === 'JSXNamespacedName'
    ? `${attribute.name.namespace.name}:${attribute.name.name.name}`
    : attribute.name.name

export default {
  meta: { name: 'app' },
  rules: {
    classes: rule((context) =>
      eachString((text, node) => {
        for (const [pattern, message] of CLASSES) {
          if (pattern.test(text)) context.report({ node, message })
        }
        if (SHADOW.test(text) && !text.includes('bg-popover')) {
          const message =
            'Only what floats above the page (bg-popover) has a shadow: use a hairline border.'
          context.report({ node, message })
        }
      }),
    ),

    translated: rule((context) => ({
      JSXText(node) {
        if (isWords(node.value)) {
          context.report({
            node,
            message: 'Text on screen comes from t(), with its key in fr.json and en.json.',
          })
        } else if (/^\s*:/.test(node.value) && node.parent.children?.[0] !== node) {
          context.report({
            node,
            message: "French wants a space before a colon: t('common.labelColon', { label }).",
          })
        }
      },
      JSXAttribute(node) {
        const value =
          node.value?.type === 'JSXExpressionContainer' ? node.value.expression : node.value
        if (
          TEXT_PROPS.has(nameOf(node)) &&
          value?.type === 'Literal' &&
          isWords(String(value.value))
        ) {
          context.report({
            node,
            message: 'Text on screen comes from t(), with its key in fr.json and en.json.',
          })
        }
      },
    })),

    'known-key': rule((context) => ({
      CallExpression(node) {
        const key = node.arguments[0]
        if (!isT(node.callee) || key?.type !== 'Literal' || typeof key.value !== 'string') return
        if (!translationKeys().has(key.value)) {
          context.report({
            node: key,
            message: `No text has the key "${key.value}": add it to fr.json and en.json.`,
          })
        }
      },
    })),

    'masked-amount': rule((context) => ({
      'NewExpression, CallExpression'(node) {
        const { callee } = node
        if (callee.type !== 'MemberExpression') return
        const intl = callee.object.name === 'Intl' && callee.property.name === 'NumberFormat'
        if (intl || callee.property.name === 'toLocaleString') {
          const message =
            'Privacy mode cannot mask this figure: amounts go through <CurrencyDisplay> or useMoney(), other numbers through lib/utils.ts.'
          context.report({ node, message })
        }
      },
    })),

    'raw-error': rule((context) => ({
      MemberExpression(node) {
        const { object, property } = node
        const message =
          'It may hold internals: show formatApiError(err, t) or extractErrorMessage (lib/errors.ts).'
        if (property.name === 'message' && /^(?:err|error|e)$/.test(object.name ?? ''))
          context.report({ node, message })
        if (property.name === 'data' && object.property?.name === 'response')
          context.report({ node, message })
      },
    })),

    'chart-dots': rule((context) => ({
      JSXOpeningElement(node) {
        if (!['Area', 'Line'].includes(node.name.name)) return
        if (!node.attributes.some((a) => a.type === 'JSXAttribute' && nameOf(a) === 'dot')) {
          context.report({
            node,
            message: 'Curves carry no dots at rest: dot={false}, and activeDot for the hover.',
          })
        }
      },
    })),
  },
}
