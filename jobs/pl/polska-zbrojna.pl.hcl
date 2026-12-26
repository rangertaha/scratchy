job "polska-zbrojna.pl" {
  domains    = ["polska-zbrojna.pl"]
  start_urls = [
    "https://polska-zbrojna.pl/",
    "https://polska-zbrojna.pl/Services/Feed.svc/GetArticleFeed",
    "https://polska-zbrojna.pl/Services/Feed.svc/GetArticleInMagazineFeed",
    "https://polska-zbrojna.pl/Services/Feed.svc/GetVideoFeed",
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
    allow         = ["^/Services/Feed\\.svc/GetArticleFeed$", "^/Services/Feed\\.svc/GetArticleInMagazineFeed$", "^/Services/Feed\\.svc/GetVideoFeed$"]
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
    country = "PL"
  }
}
