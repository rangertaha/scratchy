job "premiumeconomyflightstoamritsar.blogspot.com" {
  title      = "Premium Economy Flights to Amritsar"
  lang       = "en"
  topics     = ["economy, business and finance"]
  domains    = ["premiumeconomyflightstoamritsar.blogspot.com"]
  start_urls = [
    "https://premiumeconomyflightstoamritsar.blogspot.com/",
    "https://premiumeconomyflightstoamritsar.blogspot.com/feeds/posts/default",
    "https://premiumeconomyflightstoamritsar.blogspot.com/feeds/posts/default?alt=rss",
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
