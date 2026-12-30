import { useMutation } from '@tanstack/react-query'

/**
 * `useMutation` for a call that leaves nothing on screen out of date: a preview, an export, a test,
 * a step of a sign-in, a job whose result comes later. Any other one is `useInvalidatingMutation`.
 */
export const useReadOnlyMutation = useMutation
