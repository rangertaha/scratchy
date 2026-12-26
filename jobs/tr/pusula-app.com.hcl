job "pusula-app.com" {
  enabled    = false
  schedule   = "1 13 * * *"
  domains    = ["pusula-app.com", "yolpuqcrnlxtlyrowpdv.supabase.co"]
  start_urls = ["https://pusula-app.com/", "https://yolpuqcrnlxtlyrowpdv.supabase.co/functions/v1/rss-feed"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["yolpuqcrnlxtlyrowpdv.supabase.co"]
    allow         = ["^/functions/v1/rss\\-feed$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/?$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country = "TR"
  }
}
