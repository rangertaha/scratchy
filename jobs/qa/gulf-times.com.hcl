job "gulf-times.com" {
  enabled  = false
  schedule = "10 20 * * *"
  topics   = ["arts, culture, entertainment and media", "mass media", "newspaper"]
  domains  = ["www.gulf-times.com"]
  start_urls = [
    "http://www.gulf-times.com/",
    "https://www.gulf-times.com/cirqwebfrom",
    "https://www.gulf-times.com/qatar",
    "https://www.gulf-times.com/region",
    "https://www.gulf-times.com/international",
    "https://www.gulf-times.com/business",
    "https://www.gulf-times.com/sport",
    "https://www.gulf-times.com/opinion",
    "https://www.gulf-times.com/community",
    "https://www.gulf-times.com/media",
    "https://www.gulf-times.com/classified",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/?$"]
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
    country = "QA"
  }
}
