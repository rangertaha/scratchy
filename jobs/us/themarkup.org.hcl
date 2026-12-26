job "themarkup.org" {
  title      = "The Markup"
  lang       = "en"
  domains    = ["themarkup.org"]
  start_urls = ["https://themarkup.org/", "https://themarkup.org/feeds/rss.xml"]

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
    allow         = ["^/feeds/rss\\.xml$"]
    content_types = ["xml"]
  }

  # Any page is read, so only what states that it is an article is kept.
  extractor "article" {
    extends = "article"

    prop "authors" {
      type = "list(string)"

      selector {
        kind     = "css"
        value    = "a.article-author__link"
        priority = 10

        transform "trim" {
        }
      }
    }

    prop "type" {
      required = true
    }
  }

  extractor "person" {
    extends = "person"

    prop "name" {
      selector {
        kind     = "css"
        value    = "h1.category-title"
        priority = 10

        transform "trim" {
        }
      }
    }

    prop "job_title" {
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 10
      }
    }

    prop "image" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:image']@content"
        priority = 10
      }
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country = "US"
  }
}
