job "foxnews.com" {
  title    = "Fox News"
  lang     = "en"
  priority = 10
  schedule = "24 8 * * *"
  domains  = ["moxie.foxnews.com", "www.foxnews.com"]
  start_urls = [
    "https://moxie.foxnews.com/google-publisher/latest.xml",
    "https://moxie.foxnews.com/google-publisher/us.xml",
    "https://moxie.foxnews.com/google-publisher/world.xml",
    "https://moxie.foxnews.com/google-publisher/politics.xml",
  ]

  rule {
    id            = "articles"
    hosts         = ["www.foxnews.com"]
    allow         = ["^/[a-z-]+/[a-z0-9-]+$"]
    deny          = ["^/(video|category|shows|person)/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "feeds"
    hosts         = ["moxie.foxnews.com"]
    allow         = ["^/google-publisher/[a-z-]+\\.xml$"]
    content_types = ["xml"]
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

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "h1.headline"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = ".article-body > p"
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].author..name"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = ".author-byline .byline-text a"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].datePublished"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind  = "jsonld"
        value = "$[?(@['@type']=='NewsArticle')].dateModified"
        transform "date" {
        }
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
