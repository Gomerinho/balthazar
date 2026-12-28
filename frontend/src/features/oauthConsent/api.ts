import type * as Gen from '@/types/api.gen'
import { api } from '@/lib/api-client'

type ConsentInfoRaw = Gen.ConsentInfoResponse

/** The pending `/oauth2/authorize` request the consent screen renders and approves/denies. */
export interface ConsentInfo {
  clientName: string
  requestedScopes: string[]
  state?: string
}

export interface GetConsentInfoParams {
  clientId: string
  /** Space-delimited scope string, exactly as received in the `/consent` redirect's query string. */
  scope?: string
  state?: string
}

export const oauthConsentApi = {
  getConsentInfo: ({ clientId, scope, state }: GetConsentInfoParams) =>
    api
      .get<ConsentInfoRaw>('/oauth2/consent-info', {
        params: { client_id: clientId, scope, state },
      })
      .then((r): ConsentInfo => ({
        clientName: r.data.client_name,
        requestedScopes: r.data.requested_scopes,
        state: r.data.state,
      })),
}
