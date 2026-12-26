job "hn.cz" {
  enabled    = false
  schedule   = "15 18 * * *"
  domains    = ["hn.cz"]
  start_urls = ["https://hn.cz/", "https://hn.cz/?m=rss", "https://hn.cz/?m=tagsRSS&overview[tag_id]=356365"]

  rule {
    id            = "feeds"
    hosts         = ["hn.cz"]
    allow         = ["^/\\?m=rss$", "^/\\?m=tagsRSS\\&overview\\[tag_id\\]=356365$"]
    content_types = ["xml"]
  }

  rule {
    id    = "articles"
    allow = ["^/"]
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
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
    country  = "CZ"
    city     = "Prague"
    wikidata = "Q1085"
  }
}
