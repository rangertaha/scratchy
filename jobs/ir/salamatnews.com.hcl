job "salamatnews.com" {
  enabled  = false
  schedule = "53 12 * * *"
  domains  = ["www.salamatnews.com"]
  start_urls = [
    "https://www.salamatnews.com/",
    "https://www.salamatnews.com/service/NewsHealth",
    "https://www.salamatnews.com/service/DiseasesANDTreatment",
    "https://www.salamatnews.com/service/TraditionalMed",
    "https://www.salamatnews.com/service/FamilyHealth",
    "https://www.salamatnews.com/service/Pregnancy",
    "https://www.salamatnews.com/service/Diet",
    "https://www.salamatnews.com/service/Doctors",
    "https://www.salamatnews.com/service/Beauty",
    "https://www.salamatnews.com/service/Ecosystem",
    "https://www.salamatnews.com/service/campains",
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
    country = "IR"
  }
}
