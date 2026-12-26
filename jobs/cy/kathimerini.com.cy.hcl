job "kathimerini.com.cy" {
  enabled  = false
  schedule = "57 23 * * *"
  domains  = ["www.kathimerini.com.cy"]
  start_urls = [
    "http://www.kathimerini.com.cy/",
    "https://www.kathimerini.com.cy/gr/",
    "https://www.kathimerini.com.cy/gr/search/",
    "https://www.kathimerini.com.cy/gr/kypros",
    "https://www.kathimerini.com.cy/gr/politiki",
    "https://www.kathimerini.com.cy/gr/athlitismos",
    "https://www.kathimerini.com.cy/gr/oikonomiki",
    "https://www.kathimerini.com.cy/gr/ellada",
    "https://www.kathimerini.com.cy/gr/kosmos",
    "https://www.kathimerini.com.cy/gr/politismos",
    "https://www.kathimerini.com.cy/gr/geek",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/gr/$",
      "^/gr/athlitismos$",
      "^/gr/ellada$",
      "^/gr/geek$",
      "^/gr/kosmos$",
      "^/gr/kypros$",
      "^/gr/oikonomiki$",
      "^/gr/politiki$",
      "^/gr/politismos$",
      "^/gr/search/$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/gr/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country = "CY"
  }
}
