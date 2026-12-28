/**
 * `Generated` with some fields narrowed, where the Rust type only says `String`. TypeScript refuses
 * a field Rust does not have, or a type Rust could not send.
 */
export type Refine<
  Generated,
  Narrowed extends { [K in keyof Narrowed]: K extends keyof Generated ? Generated[K] : never },
> = Omit<Generated, keyof Narrowed> & Narrowed

/**
 * A request whose `Field`s the frontend must fill in, and whose `Cleared` fields it must send even as
 * `null`. Rust takes them all as `Option`, to answer a missing one with its own error.
 */
export type Needs<
  Request,
  Field extends keyof Request,
  Cleared extends keyof Request = never,
> = Omit<Request, Field | Cleared> & { [K in Field]-?: NonNullable<Request[K]> } & {
  [K in Cleared]-?: Exclude<Request[K], undefined>
}
