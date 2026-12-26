job "diarioelmarino.cl" {
  schedule = "43 10 * * *"
  domains  = ["www.diarioelmarino.cl"]
  start_urls = [
    "http://www.diarioelmarino.cl/",
    "https://www.diarioelmarino.cl/categoria/nacional/",
    "https://www.diarioelmarino.cl/categoria/colchagua/",
    "https://www.diarioelmarino.cl/categoria/valparaiso/",
    "https://www.diarioelmarino.cl/categoria/opinion/",
    "https://www.diarioelmarino.cl/categoria/sociedad/",
    "https://www.diarioelmarino.cl/categoria/deporte/",
    "https://www.diarioelmarino.cl/categoria/politica/",
    "https://www.diarioelmarino.cl/categoria/editorial/",
    "https://www.diarioelmarino.cl/categoria/legales/",
    "https://www.diarioelmarino.cl/categoria/actualidad/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "articles"
    allow         = ["^/categoria/[a-z0-9-]+/?$"]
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
    country  = "CL"
    city     = "Pichilemu"
    wikidata = "Q25304"
  }
}
