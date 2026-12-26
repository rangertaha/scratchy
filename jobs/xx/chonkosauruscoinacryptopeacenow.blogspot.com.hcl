job "chonkosauruscoinacryptopeacenow.blogspot.com" {
  title      = "CHONKOSAURUSCOIN A CRYPTOPEACENOW WITH 200 UTILITIES"
  lang       = "fr"
  topics     = ["economy, business and finance"]
  domains    = ["chonkosauruscoinacryptopeacenow.blogspot.com"]
  start_urls = [
    "https://chonkosauruscoinacryptopeacenow.blogspot.com/",
    "https://chonkosauruscoinacryptopeacenow.blogspot.com/feeds/posts/default",
    "https://chonkosauruscoinacryptopeacenow.blogspot.com/feeds/posts/default?alt=rss",
  ]

  rule {
    id = "articles"
    allow = ["^/[0-9]{4}/[0-9]{2}/.+"]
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

  rule {
    id            = "feeds"
    allow         = ["^/feeds/posts/default$", "^/feeds/posts/default\\?alt=rss$"]
    content_types = ["xml"]
  }

  rule {
    id            = "home"
    allow         = ["^/$"]
    content_types = ["html"]
  }

  # Its articles don't state a type, but their address tells them.
  extractor "article" {
    extends = "article"

    prop "title" {
      required = true
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
