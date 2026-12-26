job "alanba.com.kw" {
  enabled  = false
  schedule = "55 2 * * *"
  domains  = ["www.alanba.com.kw"]
  start_urls = [
    "http://www.alanba.com.kw/newspaper/",
    "https://www.alanba.com.kw/anbavideo/reportage/",
    "https://www.alanba.com.kw/ar/opinion/",
    "https://www.alanba.com.kw/ar/last/",
    "https://www.alanba.com.kw/alwafiyat/",
    "https://www.alanba.com.kw/writers/",
    "https://www.alanba.com.kw/topicslist/",
    "https://www.alanba.com.kw/mobileapp/",
    "https://www.alanba.com.kw/en/english/",
    "https://www.alanba.com.kw/aboutus/ar/",
    "https://www.alanba.com.kw/aboutus/en/",
  ]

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
    country = "KW"
  }
}
