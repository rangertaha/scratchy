job "dlib.si" {
  schedule = "43 22 * * *"
  domains  = ["www.dlib.si"]
  start_urls = [
    "https://www.dlib.si/details/URN%3aNBN%3aSI%3aspr-MW54ASPA",
    "https://www.dlib.si/details/top",
    "https://www.dlib.si/register",
    "https://www.dlib.si/forgottenpsw",
    "https://www.dlib.si/results/",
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
    country  = "SI"
    city     = "Ptuj"
    wikidata = "Q15906"
  }
}
