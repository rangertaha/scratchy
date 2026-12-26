job "lauthentic.info" {
  enabled  = false
  schedule = "0 22 * * *"
  domains  = ["www.lauthentic.info"]
  start_urls = [
    "https://www.lauthentic.info/",
    "https://www.lauthentic.info/category/sante/",
    "https://www.lauthentic.info/category/faitsdivers/",
    "https://www.lauthentic.info/category/Affaires/",
    "https://www.lauthentic.info/category/Technologie/",
    "https://www.lauthentic.info/category/Politique/",
    "https://www.lauthentic.info/category/voyages/",
    "https://www.lauthentic.info/category/nourriture/",
    "https://www.lauthentic.info/category/Videos/",
    "https://www.lauthentic.info/category/Sports/",
    "https://www.lauthentic.info/category/International/",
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
    country = "MR"
  }
}
