job "mako.co.il" {
  enabled  = false
  schedule = "23 20 * * *"
  domains  = ["www.mako.co.il", "rcs.mako.co.il"]
  start_urls = [
    "https://www.mako.co.il/",
    "https://rcs.mako.co.il/rss/3280f8e4874a5110VgnVCM1000004801000aRCRD.xml",
    "https://rcs.mako.co.il/rss/46bbe76404864110VgnVCM1000004801000aRCRD.xml",
    "https://rcs.mako.co.il/rss/33450a2610f26110VgnVCM1000005201000aRCRD.xml",
    "https://rcs.mako.co.il/rss/888f9edb29436110VgnVCM1000005201000aRCRD.xml",
    "https://rcs.mako.co.il/rss/c7250a2610f26110VgnVCM1000005201000aRCRD.xml",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["rcs.mako.co.il"]
    allow = [
      "^/rss/3280f8e4874a5110VgnVCM1000004801000aRCRD\\.xml$",
      "^/rss/46bbe76404864110VgnVCM1000004801000aRCRD\\.xml$",
      "^/rss/33450a2610f26110VgnVCM1000005201000aRCRD\\.xml$",
      "^/rss/888f9edb29436110VgnVCM1000005201000aRCRD\\.xml$",
      "^/rss/c7250a2610f26110VgnVCM1000005201000aRCRD\\.xml$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/?$"]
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
    country = "IL"
  }
}
