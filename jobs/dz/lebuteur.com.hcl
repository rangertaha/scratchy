job "lebuteur.com" {
  enabled  = false
  schedule = "43 19 * * *"
  topics   = ["competitive sport", "football", "sport", "sport event"]
  domains  = ["www.lebuteur.com"]
  start_urls = [
    "http://www.lebuteur.com/",
    "https://www.lebuteur.com/static/contact",
    "https://www.lebuteur.com/service/jobs",
    "https://www.lebuteur.com/article/index",
    "https://www.lebuteur.com/questionReponse/detail",
    "https://www.lebuteur.com/flash/index",
    "https://www.lebuteur.com/flash/detail",
    "https://www.lebuteur.com/interview/detail",
    "https://www.lebuteur.com/interview/index",
    "https://www.lebuteur.com/competition/lives",
    "https://www.lebuteur.com/static/apropos",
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
