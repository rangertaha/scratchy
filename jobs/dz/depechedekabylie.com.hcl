job "depechedekabylie.com" {
  schedule = "29 22 * * *"
  domains  = ["www.depechedekabylie.com"]
  start_urls = [
    "http://www.depechedekabylie.com/",
    "https://www.depechedekabylie.com/evenement/",
    "https://www.depechedekabylie.com/national/",
    "https://www.depechedekabylie.com/sport/",
    "https://www.depechedekabylie.com/kabylie/",
    "https://www.depechedekabylie.com/kabylie/bgayet/",
    "https://www.depechedekabylie.com/kabylie/bouira/",
    "https://www.depechedekabylie.com/culture/",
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
    country = "DZ"
  }
}
