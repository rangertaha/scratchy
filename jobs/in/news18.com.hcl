job "news18.com" {
  title      = "News18"
  domains    = ["news18.com"]
  start_urls = [
    "https://www.news18.com/",
    "https://www.news18.com/commonfeeds/v1/eng/rss/text.xml",
    "https://www.news18.com/commonfeeds/v1/eng/rss/photogallery.xml",
    "https://www.news18.com/commonfeeds/v1/eng/rss/web-stories.xml",
  ]

  rule {
    id = "articles"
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
    allow         = ["^/commonfeeds/v1/eng/rss/text\\.xml$", "^/commonfeeds/v1/eng/rss/photogallery\\.xml$", "^/commonfeeds/v1/eng/rss/web-stories\\.xml$"]
    content_types = ["xml"]
  }

  # Any page is read, so only what states that it is an article is kept.
  extractor "article" {
    extends = "article"

    prop "type" {
      required = true
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country = "IN"
  }
}
