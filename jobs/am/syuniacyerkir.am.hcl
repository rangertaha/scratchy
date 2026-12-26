job "syuniacyerkir.am" {
  enabled  = false
  schedule = "46 8 * * *"
  domains  = ["syuniacyerkir.am"]
  start_urls = [
    "https://syuniacyerkir.am/",
    "https://syuniacyerkir.am/syunik",
    "https://syuniacyerkir.am/hayastan",
    "https://syuniacyerkir.am/special",
    "https://syuniacyerkir.am/cultural",
    "https://syuniacyerkir.am/about",
    "https://syuniacyerkir.am/contacts",
    "https://syuniacyerkir.am/artsakh",
    "https://syuniacyerkir.am/mijazgayin",
    "https://syuniacyerkir.am/mshakuyt",
    "https://syuniacyerkir.am/pdf",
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
    country  = "AM"
    city     = "Kapan"
    wikidata = "Q31583"
  }
}
