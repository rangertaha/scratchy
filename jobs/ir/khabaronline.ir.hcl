job "khabaronline.ir" {
  enabled  = false
  schedule = "21 19 * * *"
  domains  = ["www.khabaronline.ir"]
  start_urls = [
    "https://www.khabaronline.ir/",
    "https://www.khabaronline.ir/archive",
    "https://www.khabaronline.ir/service/Politics",
    "https://www.khabaronline.ir/service/Economy",
    "https://www.khabaronline.ir/service/cultures",
    "https://www.khabaronline.ir/service/society",
    "https://www.khabaronline.ir/service/World",
    "https://www.khabaronline.ir/service/sport",
    "https://www.khabaronline.ir/service/History",
    "https://www.khabaronline.ir/service/science",
    "https://www.khabaronline.ir/service/Khodroonline",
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
