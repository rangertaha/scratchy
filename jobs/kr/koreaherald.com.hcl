job "koreaherald.com" {
  enabled  = false
  schedule = "43 5 * * *"
  topics   = ["politics and government"]
  domains  = ["www.koreaherald.com"]
  start_urls = [
    "http://www.koreaherald.com/",
    "https://www.koreaherald.com/rss/newsAll",
    "https://www.koreaherald.com/rss/kh_National",
    "https://www.koreaherald.com/rss/kh_LifenCulture",
    "https://www.koreaherald.com/rss/kh_World",
    "https://www.koreaherald.com/rss/kh_Business",
    "https://www.koreaherald.com/rss/kh_Opinion",
    "https://www.koreaherald.com/rss/kh_Kpop",
    "https://www.koreaherald.com/rss/kh_Sports",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.koreaherald.com"]
    allow = [
      "^/rss/newsAll$",
      "^/rss/kh_National$",
      "^/rss/kh_LifenCulture$",
      "^/rss/kh_World$",
      "^/rss/kh_Business$",
      "^/rss/kh_Opinion$",
      "^/rss/kh_Kpop$",
      "^/rss/kh_Sports$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/article/\\d+/?$"]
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
    country  = "KR"
    city     = "Seoul"
    wikidata = "Q8684"
  }
}
