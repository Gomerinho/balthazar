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

const attributeOf = (element, name) =>
  element.attributes.find((a) => a.type === 'JSXAttribute' && nameOf(a) === name)

/** `a?.b` is an expression of its own around the member it reads. */
const unchained = (node) => (node?.type === 'ChainExpression' ? node.expression : node)

/** What an expression can end in: itself, or each branch of a condition. */
const outcomes = (node) =>
  node.type === 'ConditionalExpression'
    ? [...outcomes(node.consequent), ...outcomes(node.alternate)]
    : [node.type === 'UnaryExpression' ? node.argument : node]

/** `0`, `-0`, or a value else 0; not a choice between constants (`big ? 2 : 0` decimals). */
function endsInZero(node) {
  const ends = outcomes(node)
  return (
    ends.some((end) => end.type === 'Literal' && end.value === 0) &&
    (ends.length === 1 || ends.some((end) => end.type !== 'Literal'))
  )
}

// What a zero cannot be mistaken for a figure on: a count (not the shares held), an id, a place on
// a chart or the screen.
const NO_FIGURE = /^(?:length|size|id|x|y|t|top)$|(?<!share)Count$|^count$|Id$/

/** Whether a missing `node` is truly none: a count, an id, a coordinate, a `Map` not yet filled. */
function isNoFigure(expression) {
  const node = unchained(expression)
  if (node.type === 'LogicalExpression') return isNoFigure(node.left) && isNoFigure(node.right)
  if (node.type === 'Identifier') return NO_FIGURE.test(node.name)
  if (node.type === 'MemberExpression') {
    return node.computed ? isTicks(node.object) : NO_FIGURE.test(node.property.name)
  }
  if (node.type !== 'CallExpression') return false
  const { callee, parent } = node
  if (callee.type === 'Identifier') return NO_FIGURE.test(callee.name)
  if (callee.type !== 'MemberExpression') return false
  // `sums.set(key, (sums.get(key) ?? 0) + value)`
  if (callee.property.name === 'get') return isRunningSum(parent)
  return callee.property.name === 'at' && isTicks(callee.object)
}

const isTicks = (node) => node.type === 'Identifier' && /ticks$/i.test(node.name)

/** The fallback is what `set` adds to, on the same line. */
function isRunningSum(node) {
  let up = node
  while (up.type === 'ChainExpression' || up.type === 'LogicalExpression') up = up.parent
  return (
    up.type === 'BinaryExpression' &&
    up.parent.type === 'CallExpression' &&
    up.parent.callee.property?.name === 'set'
  )
}

/** Inside the comparator of a sort: the zero orders rows, it is not shown. */
function inSort(node) {
  let up = node
  while (up && !/Function/.test(up.type)) up = up.parent
  const call = up?.parent
  return (
    call?.type === 'CallExpression' && /^(?:sort|toSorted)$/.test(call.callee.property?.name ?? '')
  )
}

const isScreen = (context) => /src\/(?:pages|components)\//.test(context.filename)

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

    'known-key': rule((context) => {
      const check = (key) => {
        if (key?.type === 'ConditionalExpression') {
          check(key.consequent)
          check(key.alternate)
        } else if (key?.type === 'Literal' && typeof key.value === 'string') {
          if (translationKeys().has(key.value)) return
          const message = `No text has the key "${key.value}": add it to fr.json and en.json.`
          context.report({ node: key, message })
        } else if (key?.type === 'TemplateLiteral') {
          const parts = key.quasis.map((part) => part.value.cooked.replaceAll('.', '\\.'))
          const pattern = new RegExp(`^${parts.join('.+')}$`)
          if ([...translationKeys()].some((known) => pattern.test(known))) return
          const message = 'No text has a key of this shape: add it to fr.json and en.json.'
          context.report({ node: key, message })
        }
      }
      return {
        CallExpression: (node) => isT(node.callee) && check(node.arguments[0]),
      }
    }),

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

    // A failed read passed for "off" or "none": two-factor showed as disabled, no active session.
    'query-error': rule((context) => ({
      VariableDeclarator({ id, init }) {
        if (id.type !== 'ObjectPattern' || init?.type !== 'CallExpression') return
        if (!/^use[A-Z]/.test(init.callee.name ?? '')) return
        if (id.properties.some((p) => p.type === 'RestElement')) return
        const read = id.properties.map((p) => p.key.name ?? '')
        const waits = read.some((name) => ['isLoading', 'isPending'].includes(name))
        if (read.includes('data') && waits && !read.some((name) => /error/i.test(name))) {
          const message =
            'A failed read must not pass for an empty answer: take isError too, and show <ErrorState message onRetry>.'
          context.report({ node: id, message })
        }
      },
    })),

    // A balance in dollars showed as euros in the Finary import.
    'native-currency': rule((context) => ({
      JSXOpeningElement(node) {
        if (node.name.name !== 'CurrencyDisplay' || attributeOf(node, 'currency')) return
        if (node.attributes.some((a) => a.type === 'JSXSpreadAttribute')) return
        const value = unchained(attributeOf(node, 'value')?.value?.expression)
        if (
          value?.type === 'MemberExpression' &&
          ['currentBalance', 'amount', 'nativeBalance'].includes(value.property.name)
        ) {
          const message =
            'This amount is in its own currency: pass currency={...}, or show the converted value (currentBalanceEur).'
          context.report({ node, message })
        }
      },
    })),

    // Before two in the morning in Paris, the UTC date is still the day before.
    'local-date': rule((context) => ({
      CallExpression(node) {
        const { callee } = node
        if (callee.type !== 'MemberExpression') return
        const method = callee.property.name
        const from = callee.object.type === 'CallExpression' ? callee.object.callee : null
        const cutsDay =
          (['slice', 'substring'].includes(method) && node.arguments[1]?.value === 10) ||
          (method === 'split' && node.arguments[0]?.value === 'T')
        if (cutsDay && from?.type === 'MemberExpression' && from.property.name === 'toISOString') {
          const message = "It is the UTC day, not the member's: toLocalIsoDate() of lib/utils.ts."
          context.report({ node, message })
        }
        if (/^toLocale(?:Date|Time)String$/.test(method) && isScreen(context)) {
          const message =
            "It ignores the member's date format: formatDate of lib/utils.ts, or getCachedDateTimeFormat for a month or a time alone."
          context.report({ node, message })
        }
      },
    })),

    // Astryx's touch hit areas stayed on the window: 47,000 leaked DOM nodes.
    'link-ref': rule((context) => {
      const links = new Set()
      return {
        ImportDeclaration(node) {
          if (node.source.value !== 'react-router') return
          for (const { imported, local } of node.specifiers) {
            if (['Link', 'NavLink'].includes(imported?.name)) links.add(local.name)
          }
        },
        JSXOpeningElement(node) {
          const ref = links.has(node.name.name) && attributeOf(node, 'ref')
          if (ref) {
            const message =
              "React Router's links drop the cleanup a ref returns, which leaks the whole screen: attach the ref in an effect."
            context.report({ node: ref, message })
          }
        },
      }
    }),

    // "0 €" for a value the bank did not give reads as a figure, and a sum hides the missing line.
    'no-zero-fallback': rule((context) => {
      const check = (node) => {
        if (!['??', '||', '??=', '||='].includes(node.operator)) return
        if (!endsInZero(node.right) || isNoFigure(node.left) || inSort(node)) return
        const message =
          'A missing figure is not 0: show a dash, leave the figure out, or make the whole sum null (null instead of 0).'
        context.report({ node, message })
      }
      return { LogicalExpression: check, AssignmentExpression: check }
    }),

    'disable-reason': rule((context) => ({
      Program() {
        for (const comment of context.sourceCode.getAllComments()) {
          const text = comment.value.trim()
          if (!/^(?:oxlint|eslint)-disable/.test(text)) continue
          if (!/^\w+-disable(?:-next-line|-line)? [\w@/-]+(?:, [\w@/-]+)* -- \S/.test(text)) {
            const message =
              'Name the rule and say why: oxlint-disable-next-line <rule> -- <reason>.'
            context.report({ node: comment, message })
          }
        }
      },
    })),
  },
}
