job "butov.az" {
  enabled  = false
  schedule = "42 4 * * *"
  domains  = ["www.butov.az", "butov.az"]
  start_urls = [
    "http://www.butov.az/",
    "https://butov.az/rss.xml",
    "https://butov.az/xeber/herbi/rss.xml",
    "https://butov.az/xeber/sosial/rss.xml",
    "https://butov.az/xeber/kriminal/rss.xml",
    "https://butov.az/xeber/rss.xml",
    "https://butov.az/xeber/biznes/rss.xml",
    "https://butov.az/xeber/idman/rss.xml",
    "https://butov.az/xeber/siyaset/rss.xml",
    "https://butov.az/xeber/iqtisadiyyat/rss.xml",
    "https://butov.az/xeber/tehsil/rss.xml",
    "https://butov.az/xeber/saglamliq/rss.xml",
  ]

  rule {
    id    = "feeds"
    hosts = ["butov.az"]
    allow = [
      "^/rss\\.xml$",
      "^/xeber/herbi/rss\\.xml$",
      "^/xeber/sosial/rss\\.xml$",
      "^/xeber/kriminal/rss\\.xml$",
      "^/xeber/rss\\.xml$",
      "^/xeber/biznes/rss\\.xml$",
      "^/xeber/idman/rss\\.xml$",
      "^/xeber/siyaset/rss\\.xml$",
      "^/xeber/iqtisadiyyat/rss\\.xml$",
      "^/xeber/tehsil/rss\\.xml$",
      "^/xeber/saglamliq/rss\\.xml$",
    ]
    content_types = ["xml"]
  }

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
    country  = "AZ"
    city     = "Baku"
    wikidata = "Q9248"
  }
}
