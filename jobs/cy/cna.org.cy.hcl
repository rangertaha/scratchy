job "cna.org.cy" {
  schedule = "53 1 * * *"
  domains  = ["www.cna.org.cy"]
  start_urls = [
    "http://www.cna.org.cy/",
    "https://www.cna.org.cy/about",
    "https://www.cna.org.cy/services",
    "https://www.cna.org.cy/prokhrykseis",
    "https://www.cna.org.cy/contact",
    "https://www.cna.org.cy/signin",
    "https://www.cna.org.cy/gr",
    "https://www.cna.org.cy/en",
    "https://www.cna.org.cy/tr",
    "https://www.cna.org.cy/ar",
    "https://www.cna.org.cy/politics",
  ]

  rule {
    id    = "articles"
    allow = ["^/"]
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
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
