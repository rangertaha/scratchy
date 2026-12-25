# Scratchy settings. Everything here is optional; what is commented out shows
# the default. Secrets can go in /etc/scratchy/scratchy.env instead:
# SCRATCHY_TOKEN, SCRATCHY_NATS_TOKEN, SCRATCHY_DB_PASSWORD.

# data_dir  = "/var/lib/scratchy"
# jobs_dir  = "/etc/scratchy/jobs.d"
# log_level = "info"

# The services this process runs. Running fewer than all of them needs a NATS
# server they share.
# services = ["all"]

api {
  # Listening on anything but this machine needs a token.
  # listen = "127.0.0.1:7410"
  # token  = ""
}

# Jobs and items. SQLite is enough for one server.
database "sqlite" {
  # path = "/var/lib/scratchy/scratchy.db"
}

# For more than one server:
# database "postgres" {
#   host    = "db.internal"
#   port    = 5432
#   name    = "scratchy"
#   user    = "scratchy"
#   sslmode = "verify-full"
# }

# Downloaded pages, kept for as long as a job's cache_ttl says. Every backend
# below can hold them too, to share them between servers.
cache "local" {
  # path = "/var/lib/scratchy/cache"
}

# Exported files.
storage "local" {
  # path = "/var/lib/scratchy/files"
}

# storage "gcs" {
#   bucket           = "my-bucket"
#   prefix           = "scratchy"
#   credentials_file = "/etc/scratchy/gcs.json" # or the machine's own account
# }

# storage "s3" {
#   bucket   = "my-bucket"
#   prefix   = "scratchy"
#   region   = "eu-west-1"
#   endpoint = "" # for MinIO and the like, with path_style = true
# }

# storage "azure" {
#   account   = "myaccount"
#   container = "scratchy"
# }

# Without url, a NATS server runs inside the process.
nats {
  # url      = "nats://nats.internal:4222"
  # listen   = "127.0.0.1:7411" # for scratchy nats and watch; "off" closes it
  # token    = ""               # the API's token unless set
  # replicas = 1                # copies of the data, in a cluster of 3 or more
  #
  # server_name = "node1"       # unique, and the same after a restart
  # cluster {
  #   name   = "scratchy"
  #   listen = "0.0.0.0:6222"
  #   routes = ["nats-route://node2:6222", "nats-route://node3:6222"]
  # }
}

downloader {
  # type          = "http"
  # user_agent    = "scratchy/VERSION (+https://github.com/rangertaha/scratchy)"
  # timeout       = "30s"
  # max_body      = 5242880
  # allow_private = false # crawl private addresses such as 10.0.0.0/8
}

scheduler {
  # queue           = "priority" # or "fifo" or "lifo"
  # concurrent_jobs = 100        # jobs, as a rule a domain each, crawled at once
}

# After each run the analyzer improves the job's rules by what the run showed.
analyzer {
  # learn = true
}

# How many messages one instance handles at once.
workers {
  # downloader = 16
  # spider     = 0 # one for each CPU
  # pipeline   = 4
  # exporter   = 1
}

# A job is paused when this share of its pages fails.
operator {
  # max_error_rate = 0.5
  # min_pages      = 20
}

# Middlewares run around what the services do; docs/architecture.md lists them.
# middleware "job" "limits" {
#   page_limit  = 10000
#   delay       = "500ms"
#   obey_robots = true
# }
# middleware "scheduler" "strip_params" {}
# middleware "downloader" "throttle" {} # one pace for each site, for all jobs
# middleware "downloader" "random_user_agent" {}
# middleware "downloader" "headers" {
#   headers = { Accept-Language = "en" }
# }
