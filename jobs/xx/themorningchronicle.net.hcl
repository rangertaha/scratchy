job "themorningchronicle.net" {
  domains    = ["themorningchronicle.net"]
  start_urls = [
    "https://www.themorningchronicle.net/",
    "https://www.themorningchronicle.net/feeds/posts/default",
    "https://www.themorningchronicle.net/feeds/posts/default?alt=rss",
  ]

  rule {
    id            = "articles"
    allow         = ["^/\\d{4}/\\d{2}/[^/]+\\.html"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "links"
    content_types = ["html"]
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

  extractor "article" {
    extends = "article"

    prop "title" {
      required = true
      selector {
        kind  = "css"
        value = "h3.post-title"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div.post-body"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "time.published@datetime"
        priority = 1
      }
      selector {
        kind  = "attr"
        value = "abbr.published@title"
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = "span.post-author span[itemprop=name], span.post-author .fn"
      }
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
