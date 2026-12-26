job "irishtimes.com" {
  title    = "The Irish Times"
  lang     = "en"
  enabled  = false
  schedule = "7 14 * * *"
  domains  = ["www.irishtimes.com"]
  start_urls = [
    "https://www.irishtimes.com/latest/",
    "https://www.irishtimes.com/ireland/",
    "https://www.irishtimes.com/world/",
    "https://www.irishtimes.com/business/",
  ]

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+(?:/[a-z0-9-]+)?/\\d{4}/\\d{2}/\\d{2}/[^/?#]+/$"]
    deny          = ["^/(?:podcasts|advertising-feature|sponsored)/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "sections"
    allow = [
      "^/(?:latest|ireland|world|business|politics|crime-law|health|opinion|sport|culture|life-style|environment|technology)(?:/[a-z-]+)?/$",
    ]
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

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "h1.b-it-headline"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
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
        kind     = "css"
        value    = "h2.b-it-subheadline"
        priority = 3
      }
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
        kind     = "css"
        value    = "article.b-it-article-body p.c-paragraph"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = "article p"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".b-it-byline-block .author-name"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..author..name"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$..datePublished"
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
        kind     = "jsonld"
        value    = "$..dateModified"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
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
