job "thesimplyretirementpodcast.blubrry.net" {
  title      = "The Simply Retirement Podcast"
  lang       = "en"
  topics     = ["economy, business and finance"]
  domains    = ["thesimplyretirementpodcast.blubrry.net"]
  start_urls = ["https://thesimplyretirementpodcast.blubrry.net/", "https://thesimplyretirementpodcast.blubrry.net/feed/"]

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
    allow         = ["^/feed/$"]
    content_types = ["xml"]
  }

  # Its articles don't state a type. They have a date, which other pages lack.
  extractor "article" {
    extends = "article"

    prop "published" {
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
