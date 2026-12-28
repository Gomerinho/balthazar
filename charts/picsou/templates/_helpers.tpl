{{/*
Chart name, truncated to fit a DNS label.
*/}}
{{- define "picsou.name" -}}
{{- default .Chart.Name .Values.nameOverride | trunc 63 | trimSuffix "-" }}
{{- end }}

{{/*
Fully qualified release name. Long names use a prefix and hash to avoid collisions.
Kept to 40 characters so that
"<fullname>-caisse-epargne-auth" still fits in a 63-character DNS label: the
backend accepts these plain HTTP URLs only on a single-label host name.
Java URI also requires that label to start with a letter.
*/}}
{{- define "picsou.fullname" -}}
{{- $full := .Values.fullnameOverride }}
{{- if not $full }}
{{- $name := default .Chart.Name .Values.nameOverride }}
{{- $full = .Release.Name }}
{{- if not (contains $name .Release.Name) }}
{{- $full = printf "%s-%s" .Release.Name $name }}
{{- end }}
{{- end }}
{{- if not (regexMatch "^[a-z]" $full) }}
{{- fail "Picsou fullname must start with a lowercase letter so Java can parse sidecar URL hosts; set fullnameOverride to a letter-prefixed name" }}
{{- end }}
{{- if gt (len $full) 40 }}
{{- printf "%s-%s" ($full | trunc 33 | trimSuffix "-") ($full | sha256sum | trunc 6) }}
{{- else }}
{{- $full | trimSuffix "-" }}
{{- end }}
{{- end }}

{{- define "picsou.chart" -}}
{{- printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" | trunc 63 | trimSuffix "-" }}
{{- end }}

{{- define "picsou.labels" -}}
helm.sh/chart: {{ include "picsou.chart" . }}
app.kubernetes.io/name: {{ include "picsou.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
app.kubernetes.io/part-of: picsou
{{- end }}

{{/*
Selector labels for one component. Call with (dict "ctx" $ "component" "app").
*/}}
{{- define "picsou.selectorLabels" -}}
app.kubernetes.io/name: {{ include "picsou.name" .ctx }}
app.kubernetes.io/instance: {{ .ctx.Release.Name }}
app.kubernetes.io/component: {{ .component }}
{{- end }}

{{- define "picsou.componentLabels" -}}
{{ include "picsou.labels" .ctx }}
app.kubernetes.io/component: {{ .component }}
{{- end }}

{{/*
Service name of a sidecar. Call with (dict "ctx" $ "name" "bourso-auth").
*/}}
{{- define "picsou.sidecarName" -}}
{{- printf "%s-%s" (include "picsou.fullname" .ctx) .name | trunc 63 | trimSuffix "-" }}
{{- end }}

{{/*
True when nativeSidecars is enabled and this sidecar is one of the 5 pure-HTTP
connectors compiled natively into the Rust app binary.
*/}}
{{- define "picsou.sidecar.isNative" -}}
{{- $native := list "bourso-auth" "cic-auth" "cmes-auth" "degiro-auth" "natixis-auth" -}}
{{- /* Sofidy has no sidecar image left: a sidecars.sofidy-auth entry kept from an older values file renders nothing. */}}
{{- $inProcess := list "sofidy-auth" -}}
{{- if or (has .name $inProcess) (and .ctx.Values.nativeSidecars (has .name $native)) -}}true{{- end -}}
{{- end }}

{{/*
Image reference. Call with (dict "ctx" $ "image" .Values.app.image).
*/}}
{{- define "picsou.image" -}}
{{- $tag := .image.tag | default .ctx.Values.global.imageTag | default .ctx.Chart.AppVersion }}
{{- $repository := .image.repository | default .ctx.Values.global.imageRepository }}
{{- printf "%s:%s" $repository (toString $tag) }}
{{- end }}

{{- define "picsou.pullPolicy" -}}
{{- .image.pullPolicy | default .ctx.Values.global.imagePullPolicy }}
{{- end }}

{{- define "picsou.secret.inlineValue" -}}
{{- /* Float stringification can change digits or use scientific notation. */ -}}
{{- if kindIs "float64" . -}}
{{- fail "inline secrets must not be floating-point numbers: quote the value in your values file or use --set-string" -}}
{{- end -}}
{{- /* default treats 0 and false as empty; only nil must bypass stringification. */ -}}
{{- if not (kindIs "invalid" .) -}}
{{- toString . -}}
{{- end -}}
{{- end }}

{{/* Secret holding sidecar-api-key and the optional app secrets. */}}
{{- define "picsou.secretName" -}}
{{- .Values.secrets.existingSecret | default (include "picsou.fullname" .) }}
{{- end }}

{{/* extraEnv wins over env; reject duplicates within extraEnv for server-side apply. */}}
{{- define "picsou.app.userEnv" -}}
{{- $extraNames := dict }}
{{- range .Values.app.extraEnv }}
{{- if hasKey $extraNames .name }}
{{- fail (printf "app.extraEnv contains duplicate name %s" .name) }}
{{- end }}
{{- $_ := set $extraNames .name true }}
{{- end }}
{{- range $k, $v := .Values.app.env }}
{{- if not (hasKey $extraNames $k) }}
- name: {{ $k }}
  value: {{ toString $v | quote }}
{{- end }}
{{- end }}
{{- with .Values.app.extraEnv }}
{{- toYaml . | nindent 0 }}
{{- end }}
{{- end }}

{{/* Every generated app variable can be replaced by an explicit user entry. */}}
{{- define "picsou.app.env" -}}
{{- $userEnv := include "picsou.app.userEnv" . | fromYamlArray }}
{{- $overrides := dict }}
{{- range $userEnv }}
{{- $_ := set $overrides .name true }}
{{- end }}
{{- range (include "picsou.app.defaultEnv" . | fromYamlArray) }}
{{- if not (hasKey $overrides .name) }}
{{ toYaml (list .) }}
{{- end }}
{{- end }}
{{- with $userEnv }}
{{ toYaml . }}
{{- end }}
{{- end }}

{{- define "picsou.app.defaultEnv" -}}
{{- $secret := include "picsou.secretName" . }}
- name: DATABASE_URL
  value: sqlite:///data/picsou.db
- name: APP_SIDECAR_API_KEY
  valueFrom:
    secretKeyRef:
      name: {{ $secret }}
      key: sidecar-api-key
# With persistent /data, absent keys are generated by the app (SecretBootstrap).
# Without it, require both keys even for an existing Secret.
- name: JWT_SECRET
  valueFrom:
    secretKeyRef:
      name: {{ $secret }}
      key: jwt-secret
      optional: {{ .Values.app.persistence.enabled }}
- name: CRYPTO_ENCRYPTION_KEY
  valueFrom:
    secretKeyRef:
      name: {{ $secret }}
      key: crypto-encryption-key
      optional: {{ .Values.app.persistence.enabled }}
# Optional: SSO is configured through app.env (SSO_ISSUER_URI, SSO_CLIENT_ID, ...).
# A blank secret means a public client (PKCE only).
- name: SSO_CLIENT_SECRET
  valueFrom:
    secretKeyRef:
      name: {{ $secret }}
      key: sso-client-secret
      optional: true
- name: APP_NATIVE_SIDECARS
  value: {{ .Values.nativeSidecars | quote }}
{{- range $name, $sc := .Values.sidecars }}
{{- if not (include "picsou.sidecar.isNative" (dict "ctx" $ "name" $name)) }}
- name: {{ $sc.urlEnv }}
{{- if $sc.enabled }}
  value: {{ printf "http://%s:%v" (include "picsou.sidecarName" (dict "ctx" $ "name" $name)) $sc.port | quote }}
{{- else }}
  # Never let a disabled integration resolve a different stack's Service.
  value: {{ printf "http://127.0.0.1:%v" $sc.port | quote }}
{{- end }}
{{- end }}
{{- end }}
{{- with .Values.app.enableBanking.existingSecret }}
- name: ENABLEBANKING_PRIVATE_KEY_PATH
  value: /run/secrets/enablebanking/{{ $.Values.app.enableBanking.key }}
{{- end }}
{{- end }}
