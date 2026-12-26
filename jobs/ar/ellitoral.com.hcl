job "ellitoral.com" {
  enabled  = false
  schedule = "35 9 * * *"
  domains  = ["www.ellitoral.com"]
  start_urls = [
    "http://www.ellitoral.com/",
    "https://www.ellitoral.com/busqueda",
    "https://www.ellitoral.com/um/sabalera",
    "https://www.ellitoral.com/um/tatengue",
    "https://www.ellitoral.com/titulos",
    "https://www.ellitoral.com/seccion/internacionales",
    "https://www.ellitoral.com/seccion/deportes",
    "https://www.ellitoral.com/seccion/opinion",
    "https://www.ellitoral.com/tags/aries",
    "https://www.ellitoral.com/tags/tauro",
    "https://www.ellitoral.com/tags/geminis",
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
    country  = "AR"
    city     = "Santa Fe"
    wikidata = "Q44244"
  }
}
