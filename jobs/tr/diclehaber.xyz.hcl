job "diclehaber.xyz" {
  schedule = "51 3 * * *"
  domains  = ["diclehaber.xyz"]
  start_urls = [
    "http://diclehaber.xyz/",
    "http://diclehaber.xyz/kunye",
    "http://diclehaber.xyz/Hakkimizda",
    "http://diclehaber.xyz/YasalUyari",
    "http://diclehaber.xyz/kr",
    "http://diclehaber.xyz/en",
    "http://diclehaber.xyz/HABERLER",
    "http://diclehaber.xyz/POLITIKA",
    "http://diclehaber.xyz/KADIN",
    "http://diclehaber.xyz/GENCLIK",
    "http://diclehaber.xyz/EKOLOJI",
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
    country = "TR"
  }
}
