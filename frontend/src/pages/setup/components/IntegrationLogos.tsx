import type { ComponentType } from 'react'
import type { IntegrationKey } from '@/stores/setup-flow-store'

interface LogoProps {
  className?: string
}

/** Enable Banking — official monochrome hub emblem (hollow square + 4 corner rays). */
export function EnableBankingLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path
        fillRule="evenodd"
        clipRule="evenodd"
        d="M8.4 8.4h7.2v7.2H8.4V8.4Zm2.4 2.4v2.4h2.4v-2.4h-2.4Z"
      />
      <path d="M1.2 3.1 3.1 1.2l4.8 4.8-1.9 1.9L1.2 3.1Zm19.7-1.9 1.9 1.9-4.8 4.8-1.9-1.9 4.8-4.8ZM6 16.1l1.9 1.9-4.8 4.8-1.9-1.9 4.8-4.8Zm12 0 4.8 4.8-1.9 1.9-4.8-4.8 1.9-1.9Z" />
    </svg>
  )
}

/** BoursoBank — official monochrome emblem (safari-pinned-tab). */
export function BoursoBankLogo({ className }: LogoProps) {
  return (
    <svg viewBox="105 55 480 510" fill="currentColor" className={className} aria-hidden="true">
      <path d="M554.5 69.8c-1.6.9-6.4 3.9-10.5 6.6-9.6 6.3-11.6 7.6-68 43.6-26.1 16.7-52.7 33.7-59 37.8-6.3 4-29.7 19-52 33.2-22.3 14.3-41.2 26.4-42 27-.8.5-4.2 2.7-7.5 4.8-7.1 4.3-8.1 5-15.8 10-14.8 9.5-24.8 16-29.3 18.8-29.9 19-33.8 21.6-84.2 54-10.6 6.8-19.7 12.4-20.2 12.4-.4 0-1 .3-1.2.8-.2.4-13.6 9.2-29.8 19.5-47 30-54.5 34.8-55.2 36-.4.6-.2 1.9.3 3 .9 1.6 1.9 1.8 8.2 1.2 4-.3 9.9-.8 13.2-1.1 3.3-.2 8.5-.6 11.5-.9s8.9-.7 13-1 9.5-.7 12-1c2.5-.2 7.9-.7 12-1s9.5-.8 12-1c2.5-.3 7.9-.7 12-1 9.9-.7 18.5-1.4 24-2 2.5-.2 8.3-.7 13-1 4.7-.4 10.1-.8 12-1s7.8-.6 13-1c5.2-.3 10.9-.8 12.5-1 1.7-.2 6.6-.7 11-1s10.3-.8 13-1c7.9-.7 16.4-1.4 24-2 9.3-.8 18-1.5 23.5-2 4.4-.4 16-1.3 25-2 4.5-.4 16.7-1.4 22.6-1.9 1.7-.2 3.1.2 3.1.8s3.7 12.6 8.2 26.6c4.6 14 8.7 27.1 9.3 29s1.4 4.4 1.8 5.5c1.6 4 3 8.3 9 27.5 3.4 10.7 7.5 23.3 9 28 1.6 4.7 7 21.3 12 37s13.7 42.4 19.2 59.5c5.5 17 10.4 32.3 10.9 34 5.9 18.9 9.3 27.5 11.1 28.1 1.1.3 2.4.2 2.8-.3.5-.4 2.2-8.7 4-18.3 1.7-9.6 4.2-23.6 5.5-31 1.4-7.4 2.7-14.9 3-16.5.3-1.7.8-4.6 1.1-6.5.2-1.9.9-5.8 1.5-8.5.5-2.8 2-11.3 3.4-19 3.1-17.8 3.4-19.5 4-22.5.7-3.7 3.6-20.2 3.9-22.5.2-1.1.6-3.4.9-5 .4-1.7.9-4.6 1.3-6.5 1.2-7.5 2.4-13.9 3.9-22.5.9-5 1.9-10.4 2.1-12 .3-1.7.9-5 1.4-7.5s1.6-8.6 2.5-13.5c.8-5 1.7-10.1 2-11.5.2-1.3.7-4 1-6s.8-4.7 1-6c.7-3.2 1-4.8 3.5-19.5 1.1-6.6 2.2-12.7 2.5-13.5.2-.8.7-3.5 1-6s.8-5.2 1-6 .7-3.3 1-5.5c1-6.5 1.6-10.6 2.1-12.9 1.3-5.9 2.3-11.6 2.9-15.6.3-2.5.8-5.2 1-6s.7-3.1 1-5c.8-4.8 2.4-14 3-17 .3-1.4 1.2-6.3 2-11 3.2-18.7 6.5-37.2 8.9-50 1.4-7.5 2.7-15.1 3.1-17 .3-1.9 1.4-8.5 2.5-14.5 1.1-6.1 3.1-17.3 4.5-25 1.3-7.7 2.7-15.4 3-17 .2-1.7.7-4.4 1-6 .3-1.7.8-4.1 1-5.5 1.4-6.7 3-15.9 4-22 .7-4.5 1.7-9.9 2.2-12.5.2-1.1.6-3.5.9-5.4.3-1.8.7-4.1.9-5 4.8-25 4.9-26 2.9-28.2-2.1-2.3-4-2.3-7.9-.1" />
    </svg>
  )
}

/** Fortuneo — official 4-path emblem in monochrome. */
export function FortuneoLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 134 142" fill="currentColor" className={className} aria-hidden="true">
      <path d="M44.3,69c-0.7-0.7-1.6-0.4-2,0.3l-13.2,70.7c-0.3,1.1,1.3,1.6,2,0.7l31.2-44.1c0.7-0.7,0.7-1.6,0-2.6L44.3,69z" />
      <path d="M130.3,39.4H91.1c-0.7,0-1.1,0.7-1.1,1.3l3,15.8c0,0.7,0.7,1.1,1.3,0.7l36.2-15.8C131.6,40.7,131.2,39.4,130.3,39.4z" />
      <path d="M84.9,40c0-0.4-0.7-0.7-1.1-0.7H2.2c-0.9,0-1.3,1.7-0.4,2L43,59.1c0.9,0.3,2,1.3,2.6,2l56.3,79.2c0.7,1.1,2,0.3,2-0.7L84.9,40z" />
      <path d="M48.3,27.9l36.6-11.6c2.6-0.7,2.4-1.6-0.3-2l-7.5-0.7L68.4,0.6c-0.4-0.7-1.1-0.7-1.7-0.4L51.3,10.4c-0.3,0.3-0.7,0.7-0.7,1.3l2,10.5l-5.3,3.9C45.4,27.9,45.7,28.6,48.3,27.9z" />
    </svg>
  )
}

/** La Banque Postale — official 2022 bird emblem in monochrome. */
export function LaBanquePostaleLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 36 260 126" fill="currentColor" className={className} aria-hidden="true">
      <path d="m 59.1,44.5 56,25.5 h 85.8 L 208,57.7 c 4.3,-7.4 -0.9,-16.3 -8.7,-16.3 H 59.7 c -1.9,0 -2.3,2.3 -0.6,3.1 m 3.9,110.8 73.2,-1.4 c 8.9,-0.2 19.3,-5.3 24.1,-13.5 l 11,-19.1 -112,30.3 c 2.3,1 3.3,2.3 3.7,3.7 M 254.8,80.9 H 115.1 L 1.5,152.8 c -1.4,1.1 -0.2,3.2 1.4,2.8 L 255.7,87.1 c 1.2,-0.3 2.3,-1.4 2.3,-3.1 0,-1.9 -1.6,-3.1 -3.2,-3.1" />
    </svg>
  )
}

/** Revolut — official Simple Icons monochrome R mark. */
export function RevolutLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M20.9133 6.9566C20.9133 3.1208 17.7898 0 13.9503 0H2.424v3.8605h10.9782c1.7376 0 3.177 1.3651 3.2087 3.043.016.84-.2994 1.633-.8878 2.2324-.5886.5998-1.375.9303-2.2144.9303H9.2322a.2756.2756 0 0 0-.2755.2752v3.431c0 .0585.018.1142.052.1612L16.2646 24h5.3114l-7.2727-10.094c3.6625-.1838 6.61-3.2612 6.61-6.9494zM6.8943 5.9229H2.424V24h4.4704z" />
    </svg>
  )
}

/** Bourse Direct — monochrome BD monogram mark. */
export function BourseDirectLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M2 4.5h5.2c2.2 0 3.7 1.1 3.7 2.9 0 1.2-.7 2.1-1.9 2.5 1.5.4 2.3 1.4 2.3 2.9 0 2.1-1.6 3.7-4.1 3.7H2v-12Zm2.8 4.4h2c.9 0 1.4-.4 1.4-1.1s-.5-1.1-1.4-1.1h-2v2.2Zm0 5.3h2.2c1 0 1.6-.5 1.6-1.3s-.6-1.3-1.6-1.3H4.8v2.6Z" />
      <path d="M13 4.5h3.8c3.3 0 5.2 2.2 5.2 6s-1.9 6-5.2 6H13v-12Zm2.8 9.6h1c1.6 0 2.4-1.2 2.4-3.6s-.8-3.6-2.4-3.6h-1v7.2Z" />
      <rect x="2" y="18.2" width="20" height="2" rx="1" />
    </svg>
  )
}

/** Trade Republic — official monochrome mark from public/providers/trade-republic.svg. */
export function TradeRepublicLogo({ className }: LogoProps) {
  return (
    <svg viewBox="-4 -8 84 82" fill="currentColor" className={className} aria-hidden="true">
      <path
        fillRule="evenodd"
        clipRule="evenodd"
        d="M25.3,4.8L0,13v23.5l25.3-8.2c2-0.6,4.1-0.6,6.1,0.1l9.3,3.2c2,0.7,4.1,0.7,6.1,0.1l29.9-8.2V0L46.8,8.2c-2,0.6-4.1,0.6-6.1-0.1l-9.3-3.2C29.5,4.3,27.3,4.2,25.3,4.8z M25.3,33.3L0,41.5V65l25.3-8.2c2-0.6,4.1-0.6,6.1,0.1l9.3,3.2c2,0.7,4.1,0.7,6.1,0.1L76.8,52V28.5l-29.9,8.2c-2,0.6-4.1,0.6-6.1-0.1l-9.3-3.2C29.5,32.8,27.3,32.7,25.3,33.3z"
      />
    </svg>
  )
}

/** Finary — official monochrome emblem. */
export function FinaryLogo({ className }: LogoProps) {
  return (
    <svg viewBox="-1 4 20 18" fill="currentColor" className={className} aria-hidden="true">
      <path
        fillRule="evenodd"
        clipRule="evenodd"
        d="M6 6.42847C2.68629 6.42847 0 9.11476 0 12.4285H12C15.3137 12.4285 18 9.74218 18 6.42847H6ZM6 13.9285C2.68629 13.9285 0 16.6148 0 19.9285H5.57143C8.88514 19.9285 11.5714 17.2422 11.5714 13.9285H6Z"
      />
    </svg>
  )
}

/** Crypto exchanges — official Simple Icons monochrome Bitcoin emblem. */
export function BitcoinLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M23.638 14.904c-1.602 6.43-8.113 10.34-14.542 8.736C2.67 22.05-1.244 15.525.362 9.105 1.962 2.67 8.475-1.243 14.9.358c6.43 1.605 10.342 8.115 8.738 14.548v-.002zm-6.35-4.613c.24-1.59-.974-2.45-2.64-3.03l.54-2.153-1.315-.33-.525 2.107c-.345-.087-.705-.167-1.064-.25l.526-2.127-1.32-.33-.54 2.165c-.285-.067-.565-.132-.84-.2l-1.815-.45-.35 1.407s.975.225.955.236c.535.136.63.486.615.766l-1.477 5.92c-.075.166-.24.406-.614.314.015.02-.96-.24-.96-.24l-.66 1.51 1.71.426.93.242-.54 2.19 1.32.327.54-2.17c.36.1.705.19 1.05.273l-.51 2.154 1.32.33.545-2.19c2.24.427 3.93.257 4.64-1.774.57-1.637-.03-2.58-1.217-3.196.854-.193 1.5-.76 1.68-1.93h.01zm-3.01 4.22c-.404 1.64-3.157.75-4.05.53l.72-2.9c.896.23 3.757.67 3.33 2.37zm.41-4.24c-.37 1.49-2.662.735-3.405.55l.654-2.64c.744.18 3.137.524 2.75 2.084v.006z" />
    </svg>
  )
}

/** Crypto wallets — official Simple Icons Ethereum diamond. */
export function EthereumLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M11.944 17.97L4.58 13.62 11.943 24l7.37-10.38-7.372 4.35h.003zM12.056 0L4.69 12.223l7.365 4.354 7.365-4.35L12.056 0z" />
    </svg>
  )
}

/** Wise — official Simple Icons monochrome fast-flag emblem. */
export function WiseLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M6.488 7.469 0 15.05h11.585l1.301-3.576H7.922l3.033-3.507.01-.092L8.993 4.48h8.873l-6.878 18.925h4.706L24 .595H2.543l3.945 6.874Z" />
    </svg>
  )
}

/** CIC — official C-I-C lettermark from cic.fr/logo.svg. */
export function CicLogo({ className }: LogoProps) {
  return (
    <svg viewBox="8 4 100 42" fill="currentColor" className={className} aria-hidden="true">
      <path d="m39.7 35.2-1 3.8c-2.8 1.3-5.8 2-9 2-9.7 0-17-6-17-15.3 0-11.7 8.2-17.2 18-17.2 3.2 0 6.3.7 9.3 2.2-.3 1.5-.7 3-1 4.7h-.7c-1.7-2.5-4.5-4-7.5-4.2-7.5 0-10.5 7.2-10.5 13.8 0 7.8 3.8 13.2 10.8 13.2 3-.2 6-1.3 8.2-3.3l.4.3zm63.5 0-1 3.8c-2.8 1.3-5.8 2-9 2-9.7 0-17-6-17-15.3 0-11.8 8.2-17.2 18-17.2 3.2 0 6.3.7 9.3 2.2-.3 1.5-.7 3-1 4.7h-.7c-1.7-2.5-4.5-4-7.5-4.2-7.5 0-10.5 7.2-10.5 13.8 0 7.8 3.7 13.2 10.8 13.2 3-.2 6-1.3 8.2-3.3l.4.3z" />
      <path d="M52.5 10.1h10.8v30H52.5v-30z" />
    </svg>
  )
}

/** Crédit Mutuel / CMES — official monochrome safari-pinned-tab emblem. */
export function CmesLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 40 700 620" fill="currentColor" className={className} aria-hidden="true">
      <path d="M275.4 46.8c-8.1.2-10.5.6-11.7 2-1.3 1.4-33.1 56-45.2 77.7-2.2 3.8-4.4 7.8-5 8.7-.5.9-1.7 2.9-2.6 4.5-4.2 7.5-7.9 13.9-20.9 36.4-7.8 13.3-15.5 26.7-17.2 29.8-4.7 8.4-17.9 31.2-19.7 34.1-1.3 2-.5 1.6 3.9-1.7 3-2.4 6.2-4.9 7-5.7 2.5-2.4 22.8-12.4 29.4-14.5 15.4-4.9 23.7-6.2 39.1-6.3 8.3 0 18 .5 21.6 1.1 17.1 2.9 39.9 12.7 53.7 23.4 7.3 5.5 20.1 18.3 23.6 23.5l2.9 4.2-3.1 6.4c-2.9 5.8-8.7 21.7-9.8 26.6-.2 1.1-.6 3-.9 4.2-2.9 12.4-3.4 17.4-3.1 35.8.3 17 .7 20.8 2.9 29.5 3.4 13.4 7.3 24.8 10.7 31.6l2.8 5.6-5.7 6.9c-6.8 8.1-15 15.8-23.5 21.8-14.6 10.5-38.4 19.8-54.4 21.3-13.3 1.2-31.2.7-40.2-1.2-1.4-.3-3.4-.7-4.5-.9-10.9-2.2-30.1-11-41.5-19.2-26.3-18.7-42.9-44.3-50-76.7-1.9-8.5-2.5-34.5-1-41 .4-2 .5-3.7.1-3.7-.9 0-18.1 29.2-71.6 122-12.2 21.2-26.6 46-31.9 55.1L0 504.8l16.3 28.3c9 15.6 23.3 40.3 31.7 54.9 8.4 14.6 16.1 28.1 17.2 30 1.1 1.9 6.1 10.6 11.1 19.2l9.2 15.8h111.9c61.6 0 111.7-.2 111.5-.4-.2-.2-3.5-1.6-7.4-3.1-21.8-8.7-46.4-29.7-57.1-48.9-8.2-14.5-13.7-29.8-16.9-47.1-.7-4-.7-26.8.1-32.5 1.5-11.9 8.1-32.7 11-35.1.8-.7 2.7-1.4 4.2-1.5 1.5-.2 5.2-.6 8.2-.9 39-4.1 76.9-25.6 101.9-57.5 8.1-10.4 7.9-10.2 13.6-9.6 8.4.9 11.6 1.6 20.7 4.6 43 14.3 74.7 51.3 82.2 96 1.3 7.7 1.4 27.3.2 37-2.4 19-10.6 39.8-21.4 54.5-6.5 8.7-22.6 24.3-30.7 29.7-6 4-16.9 9.8-25.5 13.6-1.8.8 26.9 1.1 110.1 1.1l112.5.1 6.7-11.8c3.6-6.4 7.1-12.2 7.7-12.9.5-.7 1.5-2.5 2.2-4 .7-1.5 1.7-3.5 2.4-4.3.6-.8 2.6-4.2 4.3-7.5 1.8-3.3 4.5-8 5.9-10.5 1.5-2.5 3.4-5.7 4.2-7.1.8-1.5 8-14 16-27.8s15.3-26.6 16.4-28.4c1-1.7 5.8-10.1 10.8-18.6l8.9-15.3-7.4-12.7c-4.1-6.9-9.5-16.4-12.1-21.1-2.6-4.7-6-10.5-7.5-13-1.6-2.5-15.8-27-31.6-54.5-36.7-63.6-50-86.5-52-89-1.4-1.8-1.5-1.5-.9 4.4 1.2 11.5 1 27.4-.4 35.6-8.9 53.2-52.7 95.5-105.7 102l-5 .6-5.2-7.3c-8.9-12.7-27.7-30.6-41.3-39.3-13.3-8.5-34.8-17.6-47-19.9-1.4-.3-4.8-.9-7.7-1.5-2.8-.6-7.7-1.3-10.9-1.6-8.9-1-9.8-1.6-12.2-8.2-6.4-17.8-9.2-41.2-7-58.8 1.9-15.4 8.1-33.1 16.1-46.5 18.3-30.2 46-49.8 81.8-57.8 9.7-2.2 35.4-2.8 43-1 2.4.5 5.1 1.1 5.9 1.3 10.7 2.2 21.4 6.1 31 11.4 4.7 2.5 9 4.8 9.5 5 .6.2 3.7 2.3 7 4.6s6.6 4.6 7.4 5c1.4.8-.9-3.6-5.1-9.7-1-1.4-1.8-2.9-1.8-3.2 0-.4-1.1-2.3-2.4-4.4-2.2-3.5-26.6-45.8-31.9-55.2-1.4-2.5-6.4-11.3-11.2-19.5-9.3-15.9-11.2-19.2-14.6-25.3-1.2-2-4.5-7.8-7.4-12.7-2.9-5-6.1-10.6-7.1-12.5-4.5-8.3-28.1-48.3-29.9-50.6l-2-2.5-74.5-.2c-41-.1-79.1-.1-84.6.1z" />
    </svg>
  )
}

/** CORUM — official monochrome emblem from public/providers/corum.svg. */
export function CorumLogo({ className }: LogoProps) {
  return (
    <svg viewBox="96 -8 70 70" fill="currentColor" className={className} aria-hidden="true">
      <path d="M147.17,14.31c0-7.89-7.31-14.31-16.31-14.31h-26.13v8.68s26.13,0,26.13,0c3.62,0,6.58,2.52,6.58,5.63s-2.96,5.64-6.58,5.64h-26.13v8.7h13.81c3.7,0,6.74.73,9.02,2.18,4.09,2.66,19.16,21.8,19.31,22h12.16c-.14-.17-13.71-17.41-21.45-25.49,5.79-2.3,9.59-7.4,9.59-13.03Z" />
    </svg>
  )
}

/** Actual Budget — official Simple Icons monochrome A emblem. */
export function ActualBudgetLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="m17.442 10.779.737 2.01-16.758 6.145a.253.253 0 0 1-.324-.15l-.563-1.536a.253.253 0 0 1 .15-.324zM1.13 23.309 12.036.145A.253.253 0 0 1 12.265 0h.478c.097 0 .185.055.227.142l7.036 14.455 2.206-.848c.13-.05.277.015.327.145l.587 1.526a.253.253 0 0 1-.145.327l-2.034.783 2.51 5.156a.253.253 0 0 1-.117.338l-1.47.716a.253.253 0 0 1-.339-.117l-2.59-5.322-17.37 6.682a.253.253 0 0 1-.328-.145c0-.001 0-.003-.002-.004l-.12-.33a.252.252 0 0 1 .009-.195zM12.528 4.127 4.854 20.425 18 15.369z" />
    </svg>
  )
}

/** Caisse d'Épargne — stylized monochrome squirrel emblem. */
export function CaisseEpargneLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M16.6 3.2c-2.5 0-4.6 1.7-5.1 4.1-.3 1.4.2 2.9 1.1 3.9-.9.6-1.9 1.1-3.1 1.1-1.6 0-2.7-1.1-2.7-2.6 0-1.2.8-2.2 1.9-2.4.6-.1 1-.7.9-1.3-.1-.6-.7-1-1.3-.9C5.9 5.5 4 7.7 4 10.3c0 2.9 2.2 5.1 5.1 5.1.8 0 1.6-.2 2.3-.5-.4 1.3-1.4 2.4-2.8 2.9H6.5c-.6 0-1 .4-1 1s.4 1 1 1h10.8c.6 0 1-.4 1-1 0-1.2-.8-2.2-1.9-2.5.9-1.1 1.5-2.6 1.5-4.3 0-1.2-.3-2.3-.8-3.3.7-.3 1.5-.3 2.1.1.5.3 1.2.1 1.5-.4.3-.5.1-1.2-.4-1.5-1.1-.7-2.4-.8-3.6-.3.1-.5.2-1 .2-1.5 0-1-.9-1.9-1.9-1.9h-.4Z" />
    </svg>
  )
}

/** Banque Populaire — monochrome interlocking cross-star emblem. */
export function BanquePopulaireLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M10.2 2.5h3.6v6.2l4.4-4.4 2.5 2.5-4.4 4.4h5.2v3.6h-5.2l4.4 4.4-2.5 2.5-4.4-4.4v4.2h-3.6v-4.2l-4.4 4.4-2.5-2.5 4.4-4.4H2.5v-3.6h5.2L3.3 6.8l2.5-2.5 4.4 4.4V2.5Z" />
    </svg>
  )
}

/** DEGIRO — official stacked double-bar emblem. */
export function DegiroLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <rect x="2" y="6.5" width="20" height="4.2" rx="1" />
      <rect x="2" y="13.3" width="20" height="4.2" rx="1" />
    </svg>
  )
}

/** Interactive Brokers — iconic monochrome right-triangle + dot emblem. */
export function IbkrLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M5 20.5 14.2 3.5v17H5Z" />
      <circle cx="17.8" cy="14.2" r="2.7" />
    </svg>
  )
}

/** Amundi — bold geometric monochrome A mark. */
export function AmundiLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path
        fillRule="evenodd"
        clipRule="evenodd"
        d="M10.3 3.5h3.4l6.8 17h-3.6l-1.4-3.7H8.5L7.1 20.5H3.5l6.8-17Zm1.7 4.4-2.3 6h4.6l-2.3-6Z"
      />
    </svg>
  )
}

/** Natixis Interépargne — geometric monochrome chevron-N emblem. */
export function NatixisLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M3 19.5V4.5h3.4l7.2 9.4V4.5H17v15h-3.3l-7.3-9.5v9.5H3Z" />
      <path d="m18.5 7.5 3-3v15l-3-3v-9Z" />
    </svg>
  )
}

/** Sofidy — geometric monochrome S emblem. */
export function SofidyLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M17.2 6.8c-1.1-.8-2.6-1.3-4.6-1.3-2.6 0-4.4 1.1-4.4 2.7 0 1.4 1.2 2.1 3.7 2.6l2.2.4c3.6.7 5.5 2.2 5.5 4.8 0 3.3-2.9 5.5-7.4 5.5-2.8 0-5.4-.8-7.1-2.2l1.6-2.5c1.4 1.1 3.4 1.8 5.5 1.8 2.6 0 4.2-.9 4.2-2.4 0-1.3-1-2-3.4-2.5l-2.2-.4c-3.7-.7-5.7-2.2-5.7-4.9 0-3.2 2.9-5.4 7.4-5.4 2.5 0 4.8.7 6.3 1.8l-1.6 2Z" />
    </svg>
  )
}

/** Yomoni — geometric monochrome Y emblem. */
export function YomoniLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M3.5 3.5h3.8l4.7 7.6 4.7-7.6h3.8l-6.7 10.6v6.4h-3.6v-6.4L3.5 3.5Z" />
    </svg>
  )
}

/** SimpleFIN — monochrome dorsal-fin wave emblem. */
export function SimplefinLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M12.8 3.5c-4.7 2.2-7.8 6.8-8.3 12.2 3.2-1.8 6.9-2.4 10.7-1.6 1.5.3 2.9.8 4.3 1.5-1.1-5.1-3.3-9.2-6.7-12.1Z" />
      <path d="M3 18.2c2.5-1.2 5.4-1.5 8.5-.9 2.7.5 5.4 1.5 8.5 1.1v2.1c-3.2.4-6.1-.6-8.9-1.1-2.7-.5-5.3-.3-8.1.9v-2.1Z" />
    </svg>
  )
}

/** HomeBank — monochrome house + ledger emblem. */
export function HomeBankLogo({ className }: LogoProps) {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" className={className} aria-hidden="true">
      <path d="M12 3 2.5 11.2h2.8V20h5.2v-5.2h3V20h5.2v-8.8h2.8L12 3Z" />
    </svg>
  )
}

// oxlint-disable-next-line react/only-export-components -- a map of the components above, not state
export const INTEGRATION_LOGOS: Record<IntegrationKey, ComponentType<LogoProps>> = {
  enablebanking: EnableBankingLogo,
  boursobank: BoursoBankLogo,
  boursedirect: BourseDirectLogo,
  fortuneo: FortuneoLogo,
  traderepublic: TradeRepublicLogo,
  lbp: LaBanquePostaleLogo,
  revolut: RevolutLogo,
  finary: FinaryLogo,
  crypto: BitcoinLogo,
}
