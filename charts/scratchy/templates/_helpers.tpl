{{- define "scratchy.name" -}}
{{- if contains .Chart.Name .Release.Name }}{{ .Release.Name | trunc 40 | trimSuffix "-" }}{{ else }}{{ printf "%s-%s" .Release.Name .Chart.Name | trunc 40 | trimSuffix "-" }}{{ end }}
{{- end }}

{{- define "scratchy.selector" -}}
app.kubernetes.io/name: {{ .Chart.Name }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end }}

{{- define "scratchy.labels" -}}
{{ include "scratchy.selector" . }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ .Chart.Name }}-{{ .Chart.Version }}
{{- end }}

{{- define "scratchy.secret" -}}
{{ .Values.auth.existingSecret | default (include "scratchy.name" .) }}
{{- end }}

{{- define "scratchy.account" -}}
{{- if .Values.serviceAccount.create }}{{ .Values.serviceAccount.name | default (include "scratchy.name" .) }}{{ else }}{{ .Values.serviceAccount.name | default "default" }}{{ end }}
{{- end }}

{{- define "scratchy.check" -}}
{{- $n := int .Values.replicas }}
{{- if or (lt $n 1) (eq (mod $n 2) 0) }}{{ fail "replicas must be 1, 3 or 5: a NATS cluster needs a majority" }}{{ end }}
{{- if not (has .Values.database.type (list "sqlite" "postgres")) }}{{ fail "database.type must be sqlite or postgres" }}{{ end }}
{{- if and (gt $n 1) (ne .Values.database.type "postgres") }}{{ fail "more than one replica needs database.type postgres" }}{{ end }}
{{- if eq .Values.database.type "postgres" }}
{{- if not .Values.database.postgres.host }}{{ fail "database.postgres.host is missing" }}{{ end }}
{{- if not .Values.database.postgres.secret }}{{ fail "database.postgres.secret is missing: the Secret with the password" }}{{ end }}
{{- end }}
{{- end }}

{{- /* Settings that the pods of the StatefulSet and the workers share. */ -}}
{{- define "scratchy.common" -}}
{{- if eq .Values.database.type "postgres" }}
{{- with .Values.database.postgres }}

database "postgres" {
  host    = {{ .host | quote }}
  port    = {{ int .port }}
  name    = {{ .name | quote }}
  user    = {{ .user | quote }}
  sslmode = {{ .sslmode | quote }}
}
{{- end }}
{{- end }}
{{- with .Values.config }}

{{ . | trim }}
{{- end }}
{{- end }}

{{- define "scratchy.env" -}}
- name: SCRATCHY_TOKEN
  valueFrom:
    secretKeyRef:
      name: {{ include "scratchy.secret" . }}
      key: token
- name: SCRATCHY_NATS_TOKEN
  valueFrom:
    secretKeyRef:
      name: {{ include "scratchy.secret" . }}
      key: nats-token
{{- if eq .Values.database.type "postgres" }}
- name: SCRATCHY_DB_PASSWORD
  valueFrom:
    secretKeyRef:
      name: {{ .Values.database.postgres.secret }}
      key: {{ .Values.database.postgres.key }}
{{- end }}
{{- with .Values.env }}
{{ toYaml . }}
{{- end }}
{{- end }}

{{- define "scratchy.pod" -}}
serviceAccountName: {{ include "scratchy.account" . }}
automountServiceAccountToken: false
enableServiceLinks: false
terminationGracePeriodSeconds: {{ .Values.terminationGracePeriodSeconds }}
{{- with .Values.imagePullSecrets }}
imagePullSecrets:
  {{- toYaml . | nindent 2 }}
{{- end }}
{{- with .Values.priorityClassName }}
priorityClassName: {{ . }}
{{- end }}
{{- with .Values.nodeSelector }}
nodeSelector:
  {{- toYaml . | nindent 2 }}
{{- end }}
{{- with .Values.tolerations }}
tolerations:
  {{- toYaml . | nindent 2 }}
{{- end }}
{{- end }}

{{- define "scratchy.security" -}}
allowPrivilegeEscalation: false
readOnlyRootFilesystem: true
capabilities:
  drop: [ALL]
{{- end }}
