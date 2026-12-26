job "fotomac.com.tr" {
  enabled  = false
  schedule = "48 21 * * *"
  domains  = ["www.fotomac.com.tr"]
  start_urls = [
    "https://www.fotomac.com.tr/",
    "https://www.fotomac.com.tr/rss/anasayfa",
    "https://www.fotomac.com.tr/rss/galeri/anasayfa.xml",
    "https://www.fotomac.com.tr/rss/galeri/trabzonspor.xml",
    "https://www.fotomac.com.tr/rss/galeri/galatasaray.xml",
    "https://www.fotomac.com.tr/rss/galeri/besiktas.xml",
    "https://www.fotomac.com.tr/rss/galeri/basketbol.xml",
    "https://www.fotomac.com.tr/rss/galeri/fenerbahce.xml",
    "https://www.fotomac.com.tr/rss/galeri/futbol.xml",
    "https://www.fotomac.com.tr/rss/voleybol.xml",
    "https://www.fotomac.com.tr/rss/galeri/haberler.xml",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.fotomac.com.tr"]
    allow = [
      "^/rss/anasayfa$",
      "^/rss/galeri/anasayfa\\.xml$",
      "^/rss/galeri/trabzonspor\\.xml$",
      "^/rss/galeri/galatasaray\\.xml$",
      "^/rss/galeri/besiktas\\.xml$",
      "^/rss/galeri/basketbol\\.xml$",
      "^/rss/galeri/fenerbahce\\.xml$",
      "^/rss/galeri/futbol\\.xml$",
      "^/rss/voleybol\\.xml$",
      "^/rss/galeri/haberler\\.xml$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
