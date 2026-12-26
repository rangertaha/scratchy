job "khaleejtimes.com" {
  enabled  = false
  schedule = "53 6 * * *"
  topics   = ["competitive sport", "sport"]
  domains  = ["www.khaleejtimes.com"]
  start_urls = [
    "https://www.khaleejtimes.com/",
    "https://www.khaleejtimes.com/api/v1/collections/top-section.rss",
    "https://www.khaleejtimes.com/api/v1/collections/uae.rss",
    "https://www.khaleejtimes.com/api/v1/collections/world.rss",
    "https://www.khaleejtimes.com/api/v1/collections/life-and-living.rss",
    "https://www.khaleejtimes.com/api/v1/collections/business.rss",
    "https://www.khaleejtimes.com/api/v1/collections/entertainment.rss",
    "https://www.khaleejtimes.com/api/v1/collections/sports.rss",
    "https://www.khaleejtimes.com/api/v1/collections/lifestyle.rss",
    "https://www.khaleejtimes.com/api/v1/collections/long-reads.rss",
    "https://www.khaleejtimes.com/api/v1/collections/space.rss",
    "https://www.khaleejtimes.com/api/v1/collections/jobs.rss",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.khaleejtimes.com"]
    allow = [
      "^/api/v1/collections/top\\-section\\.rss$",
      "^/api/v1/collections/uae\\.rss$",
      "^/api/v1/collections/world\\.rss$",
      "^/api/v1/collections/life\\-and\\-living\\.rss$",
      "^/api/v1/collections/business\\.rss$",
      "^/api/v1/collections/entertainment\\.rss$",
      "^/api/v1/collections/sports\\.rss$",
      "^/api/v1/collections/lifestyle\\.rss$",
      "^/api/v1/collections/long\\-reads\\.rss$",
      "^/api/v1/collections/space\\.rss$",
      "^/api/v1/collections/jobs\\.rss$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/sports/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country = "AE"
  }
}
