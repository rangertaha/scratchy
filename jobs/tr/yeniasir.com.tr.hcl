job "yeniasir.com.tr" {
  enabled  = false
  schedule = "8 15 * * *"
  domains  = ["www.yeniasir.com.tr"]
  start_urls = [
    "https://www.yeniasir.com.tr/",
    "https://www.yeniasir.com.tr/rss/anasayfa.xml",
    "https://www.yeniasir.com.tr/rss/gundem.xml",
    "https://www.yeniasir.com.tr/rss/yazarlar.xml",
    "https://www.yeniasir.com.tr/rss/karsiyaka.xml",
    "https://www.yeniasir.com.tr/rss/goztepe.xml",
    "https://www.yeniasir.com.tr/rss/spor.xml",
    "https://www.yeniasir.com.tr/rss/bucaspor.xml",
    "https://www.yeniasir.com.tr/rss/altinordu.xml",
    "https://www.yeniasir.com.tr/rss/altay.xml",
    "https://www.yeniasir.com.tr/rss/ekonomi.xml",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.yeniasir.com.tr"]
    allow = [
      "^/rss/anasayfa\\.xml$",
      "^/rss/gundem\\.xml$",
      "^/rss/yazarlar\\.xml$",
      "^/rss/karsiyaka\\.xml$",
      "^/rss/goztepe\\.xml$",
      "^/rss/spor\\.xml$",
      "^/rss/bucaspor\\.xml$",
      "^/rss/altinordu\\.xml$",
      "^/rss/altay\\.xml$",
      "^/rss/ekonomi\\.xml$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/\\d+/\\d+/\\d+/[a-z0-9-]+/?$"]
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
