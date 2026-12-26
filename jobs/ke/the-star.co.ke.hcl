job "the-star.co.ke" {
  enabled  = false
  schedule = "5 10 * * *"
  domains  = ["www.the-star.co.ke"]
  start_urls = [
    "http://www.the-star.co.ke/",
    "https://www.the-star.co.ke/search",
    "https://www.the-star.co.ke/elections",
    "https://www.the-star.co.ke/news",
    "https://www.the-star.co.ke/counties",
    "https://www.the-star.co.ke/business",
    "https://www.the-star.co.ke/health",
    "https://www.the-star.co.ke/opinion",
    "https://www.the-star.co.ke/sports",
    "https://www.the-star.co.ke/siasa",
    "https://www.the-star.co.ke/sasa",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/business$",
      "^/counties$",
      "^/elections$",
      "^/health$",
      "^/news$",
      "^/opinion$",
      "^/sasa$",
      "^/search$",
      "^/siasa$",
      "^/sports$",
    ]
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
    country  = "KE"
    city     = "Nairobi"
    wikidata = "Q3870"
  }
}
