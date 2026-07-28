#!/usr/bin/env bash
# Deploy the Naksha backend to Cloud Run: one image, a service and a job.
#
# The service (naksha-api) answers HTTP and does only fast CRUD. Everything that calls a
# model or the network — collect, vectorize, research, sections — is launched as an
# execution of the job (naksha-worker), because those take 2-10 minutes and must not be
# held open in a request. Both run the same image; the job overrides the command.
#
# Usage: ./deploy.sh          (needs env.yaml — copy env.yaml.example and fill it in)
#        ./deploy.sh --skip-build   (redeploy the current image without rebuilding)
set -euo pipefail
cd "$(dirname "$0")"

PROJECT="${GCP_PROJECT:-instilplayv1}"
REGION="${GCP_REGION:-asia-east1}"
SERVICE="${SERVICE_NAME:-naksha-api}"
JOB="${JOB_NAME:-naksha-worker}"
SA="${SA_NAME:-naksha-api}"
IMAGE="${IMAGE:-$REGION-docker.pkg.dev/$PROJECT/naksha/naksha-backend:v1}"

[[ -f env.yaml ]] || { echo "env.yaml missing — copy env.yaml.example and fill it in"; exit 1; }
grep -q 'YOUR-PASSWORD' env.yaml && { echo "env.yaml still has the DATABASE_URL placeholder"; exit 1; }

SA_EMAIL="$SA@$PROJECT.iam.gserviceaccount.com"

# --- service account -----------------------------------------------------------------
# The service calls run.jobs.run to launch executions, so it needs an identity that is
# allowed to. Default compute SA would work and is over-privileged; this one can start
# this job and read these secrets, and nothing else.
if ! gcloud iam service-accounts describe "$SA_EMAIL" --project "$PROJECT" >/dev/null 2>&1; then
  gcloud iam service-accounts create "$SA" \
    --display-name="Naksha API (launches worker jobs)" --project "$PROJECT"
fi

# --- build ---------------------------------------------------------------------------
if [[ "${1:-}" != "--skip-build" ]]; then
  gcloud builds submit --tag "$IMAGE" --project "$PROJECT" --region "$REGION"
fi

# --- job -----------------------------------------------------------------------------
# 0 retries on purpose: a half-written pipeline retried from the top double-charges the
# model and can double a corpus. Failing visibly and re-running from the UI is honest,
# and sections are individually re-runnable already.
JOB_ARGS=(
  --image "$IMAGE"
  --region "$REGION"
  --project "$PROJECT"
  --service-account "$SA_EMAIL"
  --command /app/naksha-backend
  --args run-task
  --cpu 2 --memory 2Gi
  --task-timeout 30m
  --max-retries 0
  --env-vars-file env.yaml
)
if gcloud run jobs describe "$JOB" --region "$REGION" --project "$PROJECT" >/dev/null 2>&1; then
  gcloud run jobs update "$JOB" "${JOB_ARGS[@]}"
else
  gcloud run jobs create "$JOB" "${JOB_ARGS[@]}"
fi

# NOT roles/run.invoker. That grants run.jobs.run, which starts a job with its baked-in
# env — but launch_cloud_run passes NAKSHA_TASK/PROJECT/RUN as containerOverrides, and
# overrides are gated behind the separate run.jobs.runWithOverrides permission. invoker
# fails that with a 403 only at launch time, never at deploy time.
# jobsExecutorWithOverrides is the minimal role holding both; run.developer also works
# and additionally lets this SA delete and rewrite the job, which it has no business doing.
gcloud run jobs add-iam-policy-binding "$JOB" \
  --region "$REGION" --project "$PROJECT" \
  --member "serviceAccount:$SA_EMAIL" --role roles/run.jobsExecutorWithOverrides >/dev/null

# --- service -------------------------------------------------------------------------
# NAKSHA_JOB is what switches runs.rs from spawning a local child process to calling the
# Cloud Run Admin API. Its absence is what makes local development work unchanged.
# --env-vars-file is mutually exclusive with every other env-var flag (including
# --update-env-vars), so NAKSHA_JOB has to be merged into the file gcloud reads, not
# passed alongside it.
JOB_PATH="projects/$PROJECT/locations/$REGION/jobs/$JOB"

SERVICE_ENV_FILE="$(mktemp)"
trap 'rm -f "$SERVICE_ENV_FILE"' EXIT
cat env.yaml > "$SERVICE_ENV_FILE"
printf '\nNAKSHA_JOB: "%s"\n' "$JOB_PATH" >> "$SERVICE_ENV_FILE"

gcloud run deploy "$SERVICE" \
  --image "$IMAGE" \
  --region "$REGION" \
  --project "$PROJECT" \
  --service-account "$SA_EMAIL" \
  --allow-unauthenticated \
  --env-vars-file "$SERVICE_ENV_FILE" \
  --cpu 1 --memory 512Mi \
  --min-instances 0 --max-instances 2

# --allow-unauthenticated is safe only because NAKSHA_TOKEN gates every route except
# /health: the URL is reachable, the API is not. Cloudflare Access gates the frontend.

gcloud run services describe "$SERVICE" --project "$PROJECT" --region "$REGION" --format='value(status.url)'
