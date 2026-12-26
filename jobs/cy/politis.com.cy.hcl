job "politis.com.cy" {
  enabled  = false
  schedule = "56 6 * * *"
  domains  = ["www.politis.com.cy"]
  start_urls = [
    "http://www.politis.com.cy/",
    "https://www.politis.com.cy/kairos",
    "https://www.politis.com.cy/latest",
    "https://www.politis.com.cy/apopseis",
    "https://www.politis.com.cy/buzzlife",
    "https://www.politis.com.cy/premium",
    "https://www.politis.com.cy/search",
    "https://www.politis.com.cy/kypriako",
    "https://www.politis.com.cy/paraskinio",
    "https://www.politis.com.cy/premium/checkout",
    "https://www.politis.com.cy/photos",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/premium/checkout$"]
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
    country = "CY"
  }
}
