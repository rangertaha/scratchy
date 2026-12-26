job "aksam.com.tr" {
  enabled  = false
  schedule = "53 23 * * *"
  domains  = ["www.aksam.com.tr"]
  start_urls = [
    "http://www.aksam.com.tr/",
    "https://www.aksam.com.tr/spor/",
    "https://www.aksam.com.tr/ekonomi/",
    "https://www.aksam.com.tr/seyahat/",
    "https://www.aksam.com.tr/yazarlar/",
    "https://www.aksam.com.tr/video/haberler/",
    "https://www.aksam.com.tr/video/",
    "https://www.aksam.com.tr/venus/",
    "https://www.aksam.com.tr/magazin/",
    "https://www.aksam.com.tr/yasam/",
    "https://www.aksam.com.tr/otomobil/",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/video/haberler/$"]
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
    country  = "TR"
    city     = "Istanbul"
    wikidata = "Q406"
  }
}
