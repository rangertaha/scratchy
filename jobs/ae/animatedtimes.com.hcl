job "animatedtimes.com" {
  enabled  = false
  schedule = "44 5 * * *"
  topics = [
    "animal",
    "animation",
    "arts and entertainment",
    "arts, culture, entertainment and media",
    "environment",
    "nature",
  ]
  domains = ["animatedtimes.com"]
  start_urls = [
    "https://animatedtimes.com/",
    "https://animatedtimes.com/feed/",
    "https://animatedtimes.com/comments/feed/",
    "https://animatedtimes.com/web-stories/feed/",
    "https://animatedtimes.com/recommendations/feed/",
    "https://animatedtimes.com/author/piyush/feed/",
    "https://animatedtimes.com/author/nishanth/feed/",
    "https://animatedtimes.com/memes/feed/",
    "https://animatedtimes.com/lists/feed/",
    "https://animatedtimes.com/movies/feed/",
    "https://animatedtimes.com/celebrities/feed/",
    "https://animatedtimes.com/tvshows/feed/",
    "https://animatedtimes.com/rankings/feed/",
    "https://animatedtimes.com/tvshows/netflix/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["animatedtimes.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/web\\-stories/feed/$",
      "^/recommendations/feed/$",
      "^/author/piyush/feed/$",
      "^/author/nishanth/feed/$",
      "^/memes/feed/$",
      "^/lists/feed/$",
      "^/movies/feed/$",
      "^/celebrities/feed/$",
      "^/tvshows/feed/$",
      "^/rankings/feed/$",
      "^/tvshows/netflix/feed/$",
    ]
    content_types = ["xml"]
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
    country = "AE"
  }
}
