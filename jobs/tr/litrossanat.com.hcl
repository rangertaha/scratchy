job "litrossanat.com" {
  enabled  = false
  schedule = "51 0 * * *"
  domains  = ["www.litrossanat.com"]
  start_urls = [
    "https://www.litrossanat.com/",
    "https://www.litrossanat.com/kategori/sinema",
    "https://www.litrossanat.com/kategori/edebiyat",
    "https://www.litrossanat.com/kategori/seyahat",
    "https://www.litrossanat.com/kategori/kitaplik",
    "https://www.litrossanat.com/kategori/tiyatro",
    "https://www.litrossanat.com/kategori/muzik",
    "https://www.litrossanat.com/kategori/portre",
    "https://www.litrossanat.com/kategori/almanak",
    "https://www.litrossanat.com/kategori/kutuphane",
    "https://www.litrossanat.com/yazarlar",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/yazarlar$"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
