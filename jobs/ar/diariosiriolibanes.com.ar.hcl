job "diariosiriolibanes.com.ar" {
  schedule = "7 13 * * *"
  domains  = ["www.diariosiriolibanes.com.ar"]
  start_urls = [
    "https://www.diariosiriolibanes.com.ar/",
    "https://www.diariosiriolibanes.com.ar/Traducciones",
    "https://www.diariosiriolibanes.com.ar/Inicio",
    "https://www.diariosiriolibanes.com.ar/Actualidad/Argentina",
    "https://www.diariosiriolibanes.com.ar/Actualidad/Europa",
    "https://www.diariosiriolibanes.com.ar/Actualidad/Global",
    "https://www.diariosiriolibanes.com.ar/Actualidad/Irak",
    "https://www.diariosiriolibanes.com.ar/Actualidad/Libano",
    "https://www.diariosiriolibanes.com.ar/Actualidad/Palestina",
    "https://www.diariosiriolibanes.com.ar/Actualidad/Siria",
    "https://www.diariosiriolibanes.com.ar/Sociedad/Instituciones",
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
    city     = "Buenos Aires"
    wikidata = "Q1486"
  }
}
